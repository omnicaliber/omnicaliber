//! Runs the rules that compare sets of files, once for a whole run (ADR 0064).
//!
//! The stage runs before the files' own checks. It hands each file the findings that it
//! owns and what its directives hid, and the run report gets one record for each rule.
//! Facts stay in memory until the comparison. A file's text doesn't: the host reads a
//! file again before it quotes it, and fails the rule if the file changed.
use super::{
    capture::{self, CheckSink, Fragments},
    identity::Identities,
    linked_source::Text,
    plugins::{ParsedInputs, WorkerProse, prose_spans, source_span, whole_file_fragment},
    run::reference_inputs::ReferenceInputs,
    run_results::{
        ArtifactAccumulator, Diagnostic, Failure, FailureSubject, FileSetMember, FileSetMembers,
        FileSetRecord, Fragment, RunReport,
    },
    source_text,
    views::HostServices,
};
use crate::{
    artifacts::{evidence::Snapshot, markdown::Document},
    cancellation::Cancellation,
    config::plugins::DocumentInputs,
    extractors::ConfiguredPrograms,
    finding_management::{suppressions::Suppressions, unused_suppression::OtherStage},
    formats::Format,
    plugins::{
        CollectInput, Comparison, FactCache, FileSetRule, Host, Requested,
        facts::PreparedFacts,
        own_path,
        protocol::{self, FactLocation, SetFindingPrimary, SetFindingRelatedItem},
        read_stable,
    },
    references::{ArtifactRef, ReferenceKind, ReferenceResolver, Resolution},
    rule_id::RuleId,
    texts::Texts,
};
use futures_util::{StreamExt, stream};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The evidence to capture from each file, by the rule, the finding's position, and a slot.
/// The primary evidence is slot 0, and the related evidence follows in order.
fn evidence_by_file(
    evaluations: &[Evaluation<'_>],
) -> BTreeMap<PathBuf, Vec<(usize, usize, usize)>> {
    let mut needed: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (rule, evaluation) in evaluations.iter().enumerate() {
        for (number, finding) in evaluation.findings.iter().enumerate() {
            let places = std::iter::once(&finding.primary).chain(&finding.related);
            for (slot, place) in places.enumerate() {
                needed
                    .entry(place.file.clone())
                    .or_default()
                    .push((rule, number, slot));
            }
        }
    }
    needed
}

/// How a host runs its file-set rules.
pub(super) struct FileSetOptions<'a> {
    pub references: Option<&'a Result<ReferenceInputs, String>>,
    /// Read instead of the files on disk.
    pub texts: &'a Texts,
    /// How the run's report names a file.
    pub display: &'a (dyn Fn(&Path) -> String + Sync),
    /// Report the file sets as part of a cost estimate.
    pub planning: bool,
}

/// The file-set rules that a run needs.
#[derive(Default)]
pub struct DueFileSets {
    /// Rules to run. One that can't run is here too, because it fails.
    pub rules: Vec<FileSetRule>,
    /// Enabled rules with no member among the run's inputs.
    pub skipped: Vec<RuleId>,
    idle: Vec<FileSetRule>,
}

impl DueFileSets {
    /// Include unchanged members when checking project-wide override patterns.
    pub fn inventory(&self) -> impl Iterator<Item = &FileSetRule> {
        self.rules.iter().chain(&self.idle)
    }
}

/// Why a run leaves out a file-set rule.
pub const NO_MEMBERS: &str = "checks sets of files, and this run has none of them";

/// What the file-set rules of one run found.
pub(super) struct FileSetRun {
    records: Vec<FileSetRecord>,
    rules: Vec<RanRule>,
    inline: bool,
    /// The members by their names in the tree that supplied them.
    files: HashMap<PathBuf, MemberFile>,
    /// The member that each resolved path leads to.
    targets: HashMap<PathBuf, PathBuf>,
    planning: bool,
}

fn member_key(path: &Path, inline: bool) -> PathBuf {
    if inline {
        path.to_owned()
    } else {
        own_path(path)
    }
}

struct RanRule {
    id: RuleId,
    identity: String,
    complete: bool,
}

/// What one member gets from every rule that has it.
#[derive(Default)]
struct MemberFile {
    absolute: PathBuf,
    snapshot: Option<Snapshot>,
    /// Positions in [`FileSetRun::rules`].
    rules: BTreeSet<usize>,
    protected: BTreeSet<usize>,
    findings: Vec<(usize, Diagnostic)>,
    hidden: Vec<(usize, usize)>,
    /// What went wrong with the file's comments and directives.
    comments: Option<RunReport>,
}

const OTHER_TEXT: &str = "the rule read the text that the fixes gave this file under another \
     name; fix one name at a time to check it";

/// One file's share of a run of the file-set rules.
pub struct FileSetResult {
    pub(super) report: RunReport,
    pub(super) directives: OtherStage,
}

impl FileSetResult {
    /// The findings that the file owns, for a file that no other rule checks.
    #[must_use]
    pub fn into_report(self) -> RunReport {
        self.report
    }
}

/// One file to collect from, for one set of one rule.
#[derive(Clone, Copy)]
struct Job<'a> {
    view: Option<&'a crate::plugins::semantic_views::ResolvedView>,
    rule: usize,
    set: &'a str,
    member: usize,
    path: &'a str,
}

struct MemberInputs<'a> {
    facts: FactCache,
    prose: Option<WorkerProse>,
    parsed: ParsedInputs,
    projects: Option<&'a Result<ReferenceInputs, String>>,
    declarations: Option<Result<(PreparedFacts, protocol::Declarations), String>>,
    references: Option<Result<(protocol::FileReferences, Vec<String>), String>>,
}

impl From<&ArtifactRef> for protocol::ReferenceTarget {
    fn from(target: &ArtifactRef) -> Self {
        Self {
            project: target.project.clone(),
            path: target.path.clone(),
            revision: target.revision.clone(),
        }
    }
}

fn resolution(result: Resolution) -> protocol::ReferenceMatchResolution {
    match result {
        Resolution::Resolved(target) => protocol::ResolvedReference {
            kind: protocol::ResolvedReferenceKind::Resolved,
            target: (&target).into(),
        }
        .into(),
        Resolution::Directory { project, path } => protocol::DirectoryReference {
            kind: protocol::DirectoryReferenceKind::Directory,
            project,
            path,
        }
        .into(),
        Resolution::Missing(reason) | Resolution::MissingFragment(reason) => {
            protocol::MissingReference {
                kind: protocol::MissingReferenceKind::Missing,
                reason,
            }
            .into()
        }
        Resolution::Ambiguous(targets) => protocol::AmbiguousReference {
            kind: protocol::AmbiguousReferenceKind::Ambiguous,
            candidates: targets.iter().map(Into::into).collect(),
        }
        .into(),
        Resolution::Unavailable(reason) => protocol::UnavailableReference {
            kind: protocol::UnavailableReferenceKind::Unavailable,
            reason,
        }
        .into(),
    }
}

fn collect_references(
    host: &Host,
    projects: Option<&Result<ReferenceInputs, String>>,
    path: &Path,
    source: &str,
) -> Result<(protocol::FileReferences, Vec<String>), String> {
    let inventory = projects
        .ok_or("the references input requires a project inventory")?
        .as_ref()
        .map_err(Clone::clone)?;
    file_references(host, inventory, path, source)
}

/// Collect configured matches for a worker or a CLI preview. Keep usable matches
/// alongside any gaps in extraction or resolution.
///
/// # Errors
/// Returns an error if the origin, parser or size limit prevents collection.
pub fn file_references(
    host: &Host,
    projects: &ReferenceInputs,
    path: &Path,
    source: &str,
) -> Result<(protocol::FileReferences, Vec<String>), String> {
    const LIMIT: usize = 8 * 1_048_576;
    let (project, gap) = projects.for_collection(path);
    let from = project
        .target
        .ok_or("file is outside the project inventory")?;
    let document = match Format::from_extension(&host.extension(path)) {
        Some(Format::Markdown) => Document::parse(source),
        Some(Format::Mdx) => Document::parse_mdx(source).map_err(|error| error.to_string())?,
        _ => return Err("references needs a Markdown or MDX file".into()),
    };
    let mut references = protocol::FileReferences {
        origin: from.into(),
        matches: Vec::new(),
    };
    let mut errors: Vec<_> = gap.into_iter().map(str::to_owned).collect();
    // Count the empty envelope once, then each match and its separating comma.
    // A short identifier can expand into thousands of candidates on every use.
    let mut bytes = serde_json::to_vec(&references).map_err(|e| e.to_string())?;
    let mut size = bytes.len();
    let check_size = |size: usize| {
        if size > LIMIT {
            return Err("references input exceeds 8 MiB".to_owned());
        }
        Ok(())
    };
    check_size(size)?;
    let gaps = project
        .index
        .visit_configured(&document, from, |name, span, id_span, kind| {
            let Some(spelling) = source.get(span.clone()) else {
                errors.push(format!("invalid source span for {name}"));
                return Ok(());
            };
            let result = project.index.resolve(&kind, from);
            if let Resolution::Unavailable(reason) = &result {
                errors.push(format!("{name} at byte {}: {reason}", span.start));
            }
            let (ReferenceKind::Path { path: id, .. } | ReferenceKind::Symbol { id, .. }) = kind
            else {
                return Err(format!("expected a configured reference for {name}"));
            };
            if source.get(id_span.clone()) != Some(id.as_str()) {
                errors.push(format!(
                    "invalid capture span for {name} at byte {}",
                    span.start
                ));
                return Ok(());
            }
            let item = protocol::ReferenceMatch {
                id,
                id_span: protocol::Span {
                    start: id_span.start as u64,
                    end: id_span.end as u64,
                },
                reference_type: name.into(),
                spelling: spelling.into(),
                span: protocol::Span {
                    start: span.start as u64,
                    end: span.end as u64,
                },
                resolution: resolution(result),
            };
            bytes.clear();
            serde_json::to_writer(&mut bytes, &item).map_err(|e| e.to_string())?;
            size += bytes.len() + usize::from(!references.matches.is_empty());
            check_size(size)?;
            references.matches.push(item);
            Ok(())
        })?;
    errors.extend(gaps);
    references
        .matches
        .sort_by_key(|item| (item.span.start, item.span.end));
    Ok((references, errors))
}

/// The facts of one file, and why they may not be all of them.
#[derive(Clone)]
struct Collected {
    evidence: serde_json::Value,
    facts: Vec<Fact>,
    errors: Vec<String>,
}

#[derive(Clone)]
struct Fact {
    value: serde_json::Value,
    /// Where the fact is. Without it, the fact is about the whole file.
    spans: Option<Vec<Range<usize>>>,
    separators: Vec<usize>,
}

fn locate_fact(
    fact: protocol::Fact,
    view: Option<&crate::artifacts::prose::ProseView>,
    source: &str,
    inputs: DocumentInputs,
    declarations: Option<&PreparedFacts>,
) -> Result<Fact, String> {
    let mut separators = Vec::new();
    let spans = match &fact.location {
        None => None,
        Some(FactLocation::DeclarationLocation(location)) => {
            let prepared = declarations.ok_or("set must require declarations")?;
            if prepared.identity() != location.identity {
                return Err("declaration identity mismatch".into());
            }
            let evidence = prepared
                .evidence()
                .get(&location.fact)
                .ok_or("unknown declaration evidence")?;
            Some(vec![evidence.span.clone()])
        }
        Some(FactLocation::ProseLocation(location)) => {
            Some(prose_spans(location, view, &mut separators)?.1)
        }
        Some(FactLocation::SourceLocation(location)) => {
            Some(vec![source_span(location, source, inputs).map_err(
                |error| format!("{error}; leave out the location of a fact about the whole file"),
            )?])
        }
    };
    Ok(Fact {
        value: fact.value,
        spans,
        separators,
    })
}

/// What collecting from one file returned.
struct ReadFile {
    bytes: Option<Arc<[u8]>>,
    snapshot: Option<Snapshot>,
    results: Vec<Result<Collected, String>>,
}

/// A finding before its evidence is captured.
struct Pending {
    subject: Option<String>,
    code: Option<String>,
    message: String,
    primary: Place,
    related: Vec<Place>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Place {
    file: PathBuf,
    spans: Option<Vec<Range<usize>>>,
    separators: Vec<usize>,
}

impl Place {
    fn start(&self) -> usize {
        self.spans
            .as_ref()
            .and_then(|spans| spans.first())
            .map_or(0, |span| span.start)
    }

    fn capture(&self, captured: &Fragments<'_>) -> Result<Vec<Fragment>, String> {
        match &self.spans {
            None => Ok(vec![whole_file_fragment(captured)?]),
            Some(spans) => spans
                .iter()
                .map(|span| captured.capture(span.clone()))
                .collect(),
        }
    }
}

/// A rule while it runs.
struct Evaluation<'a> {
    comparison_errors: Vec<String>,
    comparison: Option<serde_json::Value>,
    withheld: usize,
    suppressed: usize,
    worker_targets: Option<u32>,
    examined_files: BTreeSet<String>,
    rule: &'a FileSetRule,
    /// The result of each member by set, in member order.
    sets: BTreeMap<&'a str, Vec<Option<MemberResult>>>,
    failures: Vec<String>,
    findings: Vec<Pending>,
}

struct MemberResult {
    snapshot: Option<Snapshot>,
    collected: Result<Collected, String>,
}

impl MemberResult {
    fn collection_errors(&self) -> Vec<String> {
        match &self.collected {
            Ok(collected) => collected.errors.clone(),
            Err(error)
                if self.snapshot.is_some()
                    && !error.starts_with(crate::adapter_process::CANNOT_START) =>
            {
                vec![error.clone()]
            }
            Err(_) => Vec::new(),
        }
    }

    /// Why the set is incomplete with this member.
    fn error(&self) -> Option<String> {
        match &self.collected {
            Err(error) => Some(error.clone()),
            Ok(collected) => (!collected.errors.is_empty()).then(|| collected.errors.join("; ")),
        }
    }
}

#[derive(serde::Serialize)]
struct PreviewSpan<'a> {
    #[serde(flatten)]
    range: Option<Range<usize>>,
    column: usize,
    line: usize,
    source: &'a str,
}

#[derive(serde::Serialize)]
struct PreviewFact<'a> {
    spans: Option<Vec<PreviewSpan<'a>>>,
    value: serde_json::Value,
}

#[derive(serde::Serialize)]
struct PreviewMember<'a> {
    complete: bool,
    errors: Vec<String>,
    occurrences: Vec<PreviewFact<'a>>,
    path: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot: Option<serde_json::Value>,
}

fn preview_occurrences(
    collection: Collected,
    bytes: Option<&[u8]>,
    summary: bool,
) -> (Vec<PreviewFact<'_>>, Vec<String>) {
    let source = bytes.and_then(|data| std::str::from_utf8(data).ok());
    let index = crate::artifacts::text::SourceIndex::default();
    let mut problems = collection.errors;
    let mut facts = Vec::with_capacity(collection.facts.len());
    let locate = |range: Range<usize>| {
        let location = index.location(source?, range.clone())?;
        Some(PreviewSpan {
            range: (!summary).then_some(range),
            column: location.position.column,
            line: location.position.line,
            source: location.source_text,
        })
    };
    for fact in collection.facts {
        let spans = fact.spans.map(|ranges| {
            let count = ranges.len();
            let spans: Vec<_> = ranges.into_iter().filter_map(locate).collect();
            if spans.len() != count {
                problems.push("cannot locate occurrence in collected source".into());
            }
            spans
        });
        facts.push(PreviewFact {
            value: fact.value,
            spans,
        });
    }
    (facts, problems)
}

fn finish_preview(out: &mut impl std::io::Write, report: &serde_json::Value) -> Result<(), String> {
    out.write_all(b"]").map_err(|e| e.to_string())?;
    for (key, value) in report.as_object().ok_or("invalid preview metadata")? {
        write!(out, ",{}:{}", serde_json::Value::String(key.clone()), value)
            .map_err(|e| e.to_string())?;
    }
    writeln!(out, "}}").map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}

impl Host {
    /// Write one JSON object, borrowing source spans one member at a time. Return whether collection was complete.
    ///
    /// # Errors
    /// Rejects unknown bindings, blocked programs, oversized inventories and output failures.
    pub async fn preview_view(
        &self,
        mut out: impl std::io::Write,
        summary: bool,
        name: &str,
        role: &str,
        cancel: &Cancellation,
    ) -> Result<bool, String> {
        use serde_json::json;
        let view = self.configuration().plugins().view(name, role)?;
        if let ConfiguredPrograms::Blocked { hint } = self.programs() {
            return Err(self.blocked_rule(&view.binding.provider, hint)?);
        }
        let id = RuleId::new(&view.binding.provider)?;
        let mut report = self.view_info(view).ok_or("missing provider identity")?;
        if summary {
            report = json!({"provider":report["provider"], "binding_name":name});
        }
        report["role"] = role.into();
        let (set, unmatched) = self.preview_inventory(&view.binding.inventory)?;
        let mut errors = Vec::new();
        if let Some(pattern) = unmatched {
            errors.push(format!("{pattern:?} matches no file"));
        }
        for gap in set.gaps {
            errors.push(format!("{}: {}", gap.absolute.display(), gap.reason));
        }
        let texts = self.texts();
        let references = self.configuration().project_inputs().map(|path| {
            ReferenceInputs::read(
                &path,
                self.configuration(),
                &super::run::read_log::ReadLog::default(),
                &texts,
            )
        });
        let options = FileSetOptions {
            references: references.as_ref(),
            texts: &texts,
            display: &|path| path.display().to_string(),
            planning: false,
        };
        let before = self.file_set_revision(&id, cancel);
        out.write_all(br#"{"members":["#)
            .map_err(|e| e.to_string())?;
        let mut complete = true;
        for (position, member) in set.members.into_iter().enumerate() {
            let job = Job {
                view: Some(view),
                rule: 0,
                member: 0,
                set: role,
                path: &member.path,
            };
            let (snapshot, bytes, result) = if let Some(problem) = member.problem {
                (None, None, Err(problem))
            } else {
                let mut read = self
                    .read_member(&[&id], &member.absolute, &[job], &options, cancel)
                    .await;
                (
                    read.snapshot,
                    read.bytes,
                    read.results.pop().ok_or("missing collection result")?,
                )
            };
            let (facts, problems) = match result {
                Err(error) => (Vec::new(), vec![error]),
                Ok(collection) => preview_occurrences(collection, bytes.as_deref(), summary),
            };
            complete &= problems.is_empty();
            let row = PreviewMember {
                path: &member.path,
                complete: problems.is_empty(),
                errors: problems,
                occurrences: facts,
                snapshot: (!summary).then(|| json!(snapshot)),
            };
            if position > 0 {
                out.write_all(b",").map_err(|e| e.to_string())?;
            }
            serde_json::to_writer(&mut out, &row).map_err(|e| e.to_string())?;
        }
        match (before, self.file_set_revision(&id, cancel)) {
            (Err(error), _) | (_, Err(error)) => errors.push(error),
            (Ok(a), Ok(b)) if a != b => errors.push("provider changed during collection".into()),
            _ => {}
        }
        complete &= errors.is_empty();
        report["complete"] = complete.into();
        report["errors"] = json!(errors);
        finish_preview(&mut out, &report)?;
        Ok(complete)
    }

    /// List the files of the enabled file-set rules, and find the rules that a run on
    /// `requested` needs. `selected` holds the rules that the caller named.
    ///
    /// # Errors
    /// Rejects a named rule that has no member among the inputs.
    pub fn due_file_sets(
        &self,
        requested: &[Requested],
        selected: &[String],
    ) -> Result<DueFileSets, String> {
        self.due_with_proposed(requested, selected, &[], false)
    }

    pub(super) fn due_with_proposed(
        &self,
        requested: &[Requested],
        selected: &[String],
        proposed: &[PathBuf],
        allow_idle: bool,
    ) -> Result<DueFileSets, String> {
        let mut due = DueFileSets::default();
        for rule in self.file_sets_with_proposed(selected, proposed)? {
            if rule.due(requested) {
                due.rules.push(rule);
            } else if selected.is_empty() || allow_idle {
                due.skipped.push(rule.id().clone());
                if self.configuration().has_overrides() {
                    due.idle.push(rule);
                }
            } else {
                return Err(format!("{}: {NO_MEMBERS}", rule.id()));
            }
        }
        Ok(due)
    }

    /// Run `rules` over every file of their sets. Failures are in the result.
    ///
    /// # Errors
    /// Rejects a rule that the configuration doesn't define.
    pub(super) async fn run_file_sets(
        &self,
        rules: &[FileSetRule],
        options: &FileSetOptions<'_>,
        cancel: &Cancellation,
    ) -> Result<FileSetRun, String> {
        // A set doesn't depend on the command's arguments, so each member keeps the
        // reader of its own extension.
        if self.named_format.is_some() {
            let mut host = Self::new(self.configuration().clone(), self.programs())?
                .with_jobs(self.jobs)
                .with_texts(self.texts());
            host.extractors.views.clone_from(&self.extractors.views);
            host.extractors
                .diagnostics
                .clone_from(&self.extractors.diagnostics);
            return Box::pin(host.run_file_sets(rules, options, cancel)).await;
        }
        let mut evaluations: Vec<_> = rules
            .iter()
            .map(|rule| Evaluation {
                comparison: None,
                comparison_errors: Vec::new(),
                withheld: 0,
                suppressed: 0,
                worker_targets: None,
                examined_files: BTreeSet::new(),
                rule,
                sets: rule
                    .sets
                    .iter()
                    .map(|(name, set)| (name.as_str(), set.members.iter().map(|_| None).collect()))
                    .collect(),
                failures: rule.problem.iter().cloned().collect(),
                findings: Vec::new(),
            })
            .collect();
        if let ConfiguredPrograms::Blocked { hint } = self.programs() {
            for evaluation in &mut evaluations {
                if evaluation.failures.is_empty() {
                    let id = evaluation.rule.id.as_str();
                    evaluation.failures.push(self.blocked_rule(id, hint)?);
                }
            }
        }
        let runnable: Vec<_> = evaluations
            .iter()
            .map(|evaluation| evaluation.failures.is_empty())
            .collect();
        let before = self.revisions(rules, &runnable, cancel);
        let identities = rules
            .iter()
            .map(|rule| self.file_set_identity(&rule.id, cancel))
            .collect::<Result<Vec<_>, _>>()?;
        self.collect_all(&mut evaluations, &runnable, options, cancel)
            .await?;
        for (evaluation, _) in evaluations
            .iter_mut()
            .zip(&runnable)
            .filter(|(_, run)| **run)
        {
            self.compare_sets(evaluation, options, cancel).await?;
        }
        let after = self.revisions(rules, &runnable, cancel);
        for ((evaluation, before), after) in evaluations.iter_mut().zip(before).zip(after) {
            let error = match (before, after) {
                (Some(Ok(before)), Some(Ok(after))) if before == after => continue,
                (None, _) | (_, None) => continue,
                (Some(Err(error)), _) | (_, Some(Err(error))) => error,
                _ => "worker or extractor changed during evaluation; reload and refresh required"
                    .into(),
            };
            // A program that can't start fails every file with the reason.
            if evaluation.failures.is_empty() {
                evaluation.failures.push(error);
            }
        }
        self.finish_file_sets(evaluations, identities, options, cancel)
            .await
    }

    fn revisions(
        &self,
        rules: &[FileSetRule],
        runnable: &[bool],
        cancel: &Cancellation,
    ) -> Vec<Option<Result<String, String>>> {
        rules
            .iter()
            .zip(runnable)
            .map(|(rule, run)| run.then(|| self.file_set_revision(&rule.id, cancel)))
            .collect()
    }

    /// Read each file once, and collect its facts for every rule and set that has it.
    async fn collect_all(
        &self,
        evaluations: &mut [Evaluation<'_>],
        runnable: &[bool],
        options: &FileSetOptions<'_>,
        cancel: &Cancellation,
    ) -> Result<(), String> {
        let mut jobs: BTreeMap<&Path, Vec<Job<'_>>> = BTreeMap::new();
        let mut failed = Vec::new();
        for (index, evaluation) in evaluations.iter().enumerate() {
            if !runnable[index] {
                continue;
            }
            let rule: &FileSetRule = evaluation.rule;
            for (set, listed) in &rule.sets {
                for (position, member) in listed.members.iter().enumerate() {
                    let job = Job {
                        view: self.bound_view(rule.id.as_str(), set),
                        rule: index,
                        set,
                        member: position,
                        path: &member.path,
                    };
                    match &member.problem {
                        Some(problem) => failed.push((job, problem.clone())),
                        None => jobs.entry(&member.absolute).or_default().push(job),
                    }
                }
            }
        }
        let ids: Vec<_> = evaluations.iter().map(|item| &item.rule.id).collect();
        let ids = &ids;
        let results: Vec<_> = stream::iter(jobs)
            .map(|(path, jobs)| async move {
                let read = self.read_member(ids, path, &jobs, options, cancel).await;
                (jobs, read)
            })
            .buffer_unordered(self.jobs.max(1))
            .collect()
            .await;
        let mut store = |job: Job<'_>, result: MemberResult| {
            if let Some(slot) = evaluations[job.rule]
                .sets
                .get_mut(job.set)
                .and_then(|members| members.get_mut(job.member))
            {
                *slot = Some(result);
            }
        };
        for (jobs, read) in results {
            for (job, collected) in jobs.into_iter().zip(read.results) {
                let snapshot = read.snapshot.clone();
                store(
                    job,
                    MemberResult {
                        snapshot,
                        collected,
                    },
                );
            }
        }
        for (job, problem) in failed {
            store(
                job,
                MemberResult {
                    snapshot: None,
                    collected: Err(problem),
                },
            );
        }
        Ok(())
    }

    async fn read_member(
        &self,
        ids: &[&RuleId],
        path: &Path,
        jobs: &[Job<'_>],
        options: &FileSetOptions<'_>,
        cancel: &Cancellation,
    ) -> ReadFile {
        let failed = |snapshot, error: String| ReadFile {
            bytes: None,
            snapshot,
            results: jobs.iter().map(|_| Err(error.clone())).collect(),
        };
        if cancel.cancelled() {
            return failed(None, "cancelled".into());
        }
        let text = options.texts.get(path);
        let admission = self
            .admit(
                path,
                text.as_ref().map(|text| text.len() as u64),
                &[],
                cancel,
            )
            .await;
        let captured = match text {
            Some(text) => Ok(text),
            None => self.read_text(path),
        }
        .and_then(|bytes| {
            let (sources, permit) = admission.capture(path, &bytes)?;
            Ok((bytes, sources, permit))
        });
        let (bytes, sources, _permit) = match captured {
            Ok(captured) => captured,
            Err(error) => return failed(None, error),
        };
        let snapshot = Snapshot::new(&bytes);
        let mut cache = MemberInputs {
            facts: FactCache::with_sources(sources),
            prose: None,
            parsed: ParsedInputs::default(),
            projects: options.references,
            declarations: None,
            references: None,
        };
        let mut results = Vec::with_capacity(jobs.len());
        // All jobs here see the same captured bytes and input projections.
        let mut shared = HashMap::new();
        let policy = self.file_settings(Some(path));
        for job in jobs {
            let id = ids[job.rule];
            let key = job.view.map(|view| (&view.key, job.set, job.path));
            let existing = key.and_then(|k| shared.get(&k));
            let reused = existing.is_some();
            let result = if let Some(result) = existing {
                Clone::clone(result)
            } else {
                let result = self
                    .collect_job(id, job, (path, &bytes, &snapshot), &mut cache, cancel)
                    .await;
                if let Some(key) = key {
                    shared.insert(key, result.clone());
                }
                result
            };
            if job
                .view
                .is_some_and(|view| view.binding.provider == id.as_str())
            {
                // A provider preview has no consumer policy.
                results.push(result);
                continue;
            }
            results.push(result.and_then(|mut collected| {
                let settings = policy
                    .as_ref()
                    .map_err(Clone::clone)?
                    .rules
                    .get(id.as_str())
                    .ok_or("missing member policy")?;
                collected.evidence["policy"] = serde_json::json!({
                    "enabled":settings.enabled,"severity":settings.severity,
                    "allow_inline_suppression":settings.allow_inline_suppression,
                    "confidence_threshold":settings.confidence_threshold
                });
                if let Some(mut info) = job.view.and_then(|v| self.view_info(v)) {
                    info["reused"] = reused.into();
                    let spans: Vec<_> = collected.facts.iter().map(|fact| &fact.spans).collect();
                    info["spans"] = serde_json::json!(spans);
                    collected.evidence["semantic_view"] = info;
                }
                Ok(collected)
            }));
        }
        ReadFile {
            bytes: Some(bytes),
            snapshot: Some(snapshot),
            results,
        }
    }

    fn read_text(&self, path: &Path) -> Result<Arc<[u8]>, String> {
        let limit = u64::from(self.settings().source_memory_mib) * 1_048_576;
        read_stable(path, limit).map(Arc::from)
    }

    async fn collect_job(
        &self,
        id: &RuleId,
        job: &Job<'_>,
        (path, bytes, snapshot): (&Path, &[u8], &Snapshot),
        cache: &mut MemberInputs<'_>,
        cancel: &Cancellation,
    ) -> Result<Collected, String> {
        let inputs = self.set_inputs(id, job.set)?;
        if let Some(reason) = self.lacks(path, inputs) {
            return Err(reason.into());
        }
        let source =
            std::str::from_utf8(bytes).map_err(|_| "the file isn't valid UTF-8".to_owned())?;
        let MemberInputs {
            facts,
            prose,
            parsed,
            projects,
            declarations,
            references,
        } = cache;
        if inputs.declarations && declarations.is_none() {
            *declarations = Some(self.member_declarations(path, source, facts, cancel).await);
        }
        let projection = declarations
            .as_ref()
            .filter(|_| inputs.declarations)
            .map(Result::as_ref)
            .transpose()
            .map_err(Clone::clone)?;
        let (references, failures) = if inputs.references {
            let (matches, failures) = references
                .get_or_insert_with(|| collect_references(self, *projects, path, source))
                .as_ref()
                .map_err(Clone::clone)?;
            (Some(matches), failures.as_slice())
        } else {
            (None, [].as_slice())
        };
        if inputs.prose && prose.is_none() {
            *prose = Some(self.worker_prose(path, source, facts, cancel).await);
        }
        let (view, unread) = match prose.as_ref().filter(|_| inputs.prose) {
            None => (None, [].as_slice()),
            Some(Ok((view, errors))) => (Some(view), errors.as_slice()),
            Some(Err(error)) => return Err(error.clone()),
        };
        let (fields, data, markdown_tree) = parsed.get(self, inputs, path, source)?;
        let input = CollectInput {
            markdown_tree,
            cache_source: (unread.is_empty()
                && failures.is_empty()
                && projection.is_none_or(|(_, view)| view.errors.is_empty()))
            .then_some(bytes),
            native_reference: false,
            view: job.view,
            declarations: projection.map(|(_, view)| view),
            references,
            set: job.set,
            path: job.path,
            snapshot,
            source: inputs.source.then_some(source),
            prose: view,
            front_matter: fields,
            data,
        };
        let (returned, own, dependencies) = self
            .collect(id, input, cancel, |fact| {
                locate_fact(
                    fact,
                    view,
                    source,
                    inputs,
                    projection.map(|(prepared, _)| prepared),
                )
            })
            .await?;
        // Declaration adapters cannot attest to external dependencies. A prose
        // adapter's declaration alone cannot establish a verified repair.
        let adapter = (inputs.prose || inputs.declarations)
            && self.configuration().uses_format_adapter(None, Some(path));
        let mut collected = Collected {
            evidence: serde_json::json!({
                "dependencies": dependencies,
                "views": {"source":inputs.source, "prose":inputs.prose, "data":inputs.data,
                    "markdown_tree":inputs.markdown_tree,"front_matter":inputs.front_matter,"references":inputs.references,"declarations":inputs.declarations},
                "references": references.map(|r| crate::execution::identity::digest("reference-lookups", &serde_json::json!(r))),
                "adapter": adapter,
                "adapter_dependencies": if adapter && !inputs.declarations { facts.adapter_dependencies.as_ref() } else { None },
                "directives": source.contains("omnicaliber-disable"),
            }),
            facts: Vec::new(),
            errors: unread.to_vec(),
        };
        if let Some((_, view)) = projection {
            collected.errors.extend_from_slice(&view.errors);
        }
        collected.errors.extend_from_slice(failures);
        collected.errors.extend(own);
        for fact in returned {
            match fact {
                Ok(fact) => collected.facts.push(fact),
                Err(error) => collected.errors.push(error),
            }
        }
        Ok(collected)
    }

    /// Compare one rule's facts, and keep the findings that its complete sets support.
    async fn compare_sets(
        &self,
        evaluation: &mut Evaluation<'_>,
        options: &FileSetOptions<'_>,
        cancel: &Cancellation,
    ) -> Result<(), String> {
        let mut incomplete = BTreeMap::new();
        for (name, set) in &evaluation.rule.sets {
            let members = set.members.iter().zip(&evaluation.sets[name.as_str()]);
            let mut errors: Vec<_> = members
                .filter_map(|(member, result)| {
                    let error = result.as_ref()?.error()?;
                    Some((&member.absolute, error))
                })
                .chain(
                    set.gaps
                        .iter()
                        .map(|gap| (&gap.absolute, gap.reason.clone())),
                )
                .collect();
            if errors.is_empty() {
                continue;
            }
            let others = errors.len() - 1;
            let (path, error) = errors.swap_remove(0);
            let mut message = format!(
                "set {name} is incomplete: {}: {error}",
                (options.display)(path)
            );
            if others > 0 {
                let files = if others == 1 { "file" } else { "files" };
                message = format!("{message} ({others} other {files} failed)");
            }
            incomplete.insert(name.clone(), message);
        }
        let mut withheld = 0;
        let mut failures = Vec::new();
        let collected = evaluation
            .sets
            .values()
            .flatten()
            .flatten()
            .any(|result| result.collected.is_ok());
        if collected {
            let sets = wire_sets(evaluation, &incomplete);
            match self.compare(&evaluation.rule.id, sets, cancel).await {
                Err(error) => failures.push(error),
                Ok(comparison) => {
                    evaluation.comparison = Some(comparison_evidence(&comparison));
                    evaluation.worker_targets = comparison.targets_examined;
                    evaluation.record_examined_files(
                        comparison.examined_files,
                        options,
                        &mut failures,
                    );
                    let mut reported = HashSet::new();
                    let mut withholding = HashSet::new();
                    for (index, compared) in comparison.findings.into_iter().enumerate() {
                        let pending = compared.and_then(|compared| {
                            let pending = evaluation
                                .place(compared.finding)
                                .map_err(|error| format!("findings[{index}]: {error}"))?;
                            let holds = !compared
                                .requires_complete
                                .iter()
                                .any(|set| incomplete.contains_key(set));
                            Ok((pending, holds))
                        });
                        match pending {
                            Err(error) => failures.push(error),
                            Ok((pending, holds)) => {
                                let key = (
                                    pending.primary.clone(),
                                    pending.code.clone(),
                                    pending.message.clone(),
                                );
                                if !holds {
                                    withholding.insert(key);
                                } else if reported.insert(key) {
                                    evaluation.findings.push(pending);
                                }
                            }
                        }
                    }
                    withheld = withholding.difference(&reported).count();
                    failures.extend(comparison.validation_errors);
                    failures.extend(comparison.errors.iter().cloned());
                    evaluation.comparison_errors = comparison.errors;
                }
            }
        }
        evaluation.withheld = withheld;
        if !incomplete.is_empty() {
            let mut message = incomplete.into_values().collect::<Vec<_>>().join("; ");
            if withheld > 0 {
                let findings = if withheld == 1 { "finding" } else { "findings" };
                message = format!("{message}; {withheld} {findings} withheld");
            }
            evaluation.failures.push(message);
        }
        evaluation.failures.extend(failures);
        Ok(())
    }

    /// Capture the evidence, apply the directives, and divide the results by file.
    async fn finish_file_sets(
        &self,
        mut evaluations: Vec<Evaluation<'_>>,
        identities: Vec<String>,
        options: &FileSetOptions<'_>,
        cancel: &Cancellation,
    ) -> Result<FileSetRun, String> {
        let inline = options.texts.is_inline();
        let mut files: HashMap<PathBuf, MemberFile> = HashMap::new();
        let mut targets = HashMap::new();
        for (index, evaluation) in evaluations.iter().enumerate() {
            for (name, set) in &evaluation.rule.sets {
                for (member, result) in set.members.iter().zip(&evaluation.sets[name.as_str()]) {
                    let own = member_key(&member.absolute, inline);
                    if !inline && let Ok(target) = member.absolute.canonicalize() {
                        targets.insert(target, own.clone());
                    }
                    let file = files.entry(own).or_default();
                    file.absolute.clone_from(&member.absolute);
                    file.rules.insert(index);
                    if let Some(result) = result {
                        file.snapshot = file.snapshot.take().or_else(|| result.snapshot.clone());
                    }
                }
            }
        }
        let returned = evaluations
            .iter()
            .map(|e| e.findings.len())
            .collect::<Vec<_>>();
        self.apply_member_settings(&mut evaluations, &mut files, inline)?;
        let mut quoted = self
            .quote(&mut evaluations, &mut files, options, cancel)
            .await?;
        for (index, evaluation) in evaluations.iter_mut().enumerate() {
            let producer = self.rule_producer(evaluation.rule.id.as_str())?;
            for (number, finding) in std::mem::take(&mut evaluation.findings)
                .into_iter()
                .enumerate()
            {
                let Some(fragments) = quoted.remove(&(index, number)) else {
                    continue;
                };
                let whole_file = finding.primary.spans.is_none();
                let identifying = finding.primary.spans.as_ref().map_or(1, Vec::len);
                let mut diagnostic = match fragments.and_then(|fragments| {
                    Diagnostic::new(
                        producer.clone(),
                        evaluation.rule.id.clone(),
                        finding.message,
                        fragments,
                    )
                }) {
                    Ok(diagnostic) => diagnostic,
                    Err(error) => {
                        evaluation.failures.push(error);
                        continue;
                    }
                };
                diagnostic.subject = finding.subject;
                diagnostic.finding_code = finding.code;
                diagnostic.whole_file = whole_file;
                diagnostic.identifying = Some(identifying);
                diagnostic.prose_separators = finding.primary.separators;
                if let Some(file) = files.get_mut(&member_key(&finding.primary.file, inline)) {
                    file.findings.push((index, diagnostic));
                }
            }
        }
        for (index, evaluation) in evaluations.iter_mut().enumerate() {
            let shown = files
                .values()
                .flat_map(|file| &file.findings)
                .filter(|(owner, _)| *owner == index)
                .count();
            evaluation.suppressed = returned[index].saturating_sub(shown);
        }
        let mut rules = Vec::with_capacity(evaluations.len());
        for (evaluation, identity) in evaluations.iter().zip(identities) {
            rules.push(RanRule {
                id: evaluation.rule.id.clone(),
                identity,
                complete: evaluation.failures.is_empty(),
            });
        }
        Ok(FileSetRun {
            records: evaluations
                .into_iter()
                .zip(&rules)
                .map(|(evaluation, rule)| self.record(evaluation, options, rule.identity.clone()))
                .collect(),
            rules,
            files,
            targets,
            inline,
            planning: options.planning,
        })
    }

    fn apply_member_settings(
        &self,
        evaluations: &mut [Evaluation<'_>],
        files: &mut HashMap<PathBuf, MemberFile>,
        inline: bool,
    ) -> Result<(), String> {
        let base = self.settings();
        if !self.configuration().has_overrides()
            && evaluations
                .iter()
                .all(|item| base.rules[item.rule.id.as_str()].allow_inline_suppression)
        {
            return Ok(());
        }
        // A protected rule also checks directives in members without findings.
        let mut disabled = HashSet::new();
        for (path, file) in files.iter_mut().filter(|(_, file)| file.snapshot.is_some()) {
            let settings = self.file_settings(Some(&file.absolute))?;
            for &index in &file.rules {
                let id = evaluations[index].rule.id.as_str();
                if !settings.enables(id) {
                    disabled.insert((index, path.clone()));
                } else if settings
                    .rules
                    .get(id)
                    .is_some_and(|s| !s.allow_inline_suppression)
                {
                    file.protected.insert(index);
                }
            }
        }
        if disabled.is_empty() {
            return Ok(());
        }
        for (index, evaluation) in evaluations.iter_mut().enumerate() {
            evaluation.findings.retain(|finding| {
                !disabled.contains(&(index, member_key(&finding.primary.file, inline)))
            });
        }
        Ok(())
    }

    /// Capture the fragments of each finding that no directive hides, by the finding's
    /// rule and position. Each file is read once more and released.
    async fn quote(
        &self,
        evaluations: &mut [Evaluation<'_>],
        files: &mut HashMap<PathBuf, MemberFile>,
        options: &FileSetOptions<'_>,
        cancel: &Cancellation,
    ) -> Result<HashMap<(usize, usize), Result<Vec<Fragment>, String>>, String> {
        let mut slots: HashMap<(usize, usize, usize), Result<Vec<Fragment>, String>> =
            HashMap::new();
        let mut hidden = HashSet::new();
        let mut needed = evidence_by_file(evaluations);
        for file in files.values().filter(|file| !file.protected.is_empty()) {
            needed.entry(file.absolute.clone()).or_default();
        }
        for (path, uses) in needed {
            let own = member_key(&path, options.texts.is_inline());
            let known = files.get(&own).and_then(|file| file.snapshot.clone());
            let text = match self.quoted_text(&path, known.as_ref(), options) {
                Ok(text) => text,
                Err(error) => {
                    let error = format!("{}: {error}", (options.display)(&path));
                    let protected = files.get(&own).into_iter().flat_map(|file| &file.protected);
                    for rule in uses.iter().map(|(rule, ..)| rule).chain(protected) {
                        let evaluation = &mut evaluations[*rule];
                        evaluation.findings.clear();
                        if !evaluation.failures.contains(&error) {
                            evaluation.failures.push(error.clone());
                        }
                    }
                    continue;
                }
            };
            let Ok(source) = std::str::from_utf8(&text) else {
                let error = format!(
                    "{}: a finding needs a file that is valid UTF-8",
                    (options.display)(&path)
                );
                slots.extend(uses.into_iter().map(|key| (key, Err(error.clone()))));
                continue;
            };
            let captured = Fragments::new(source);
            let mut owned = Vec::new();
            for (rule, number, slot) in uses {
                // Another file that this rule quotes can have failed the rule already.
                let Some(finding) = evaluations[rule].findings.get(number) else {
                    continue;
                };
                let place = std::iter::once(&finding.primary)
                    .chain(&finding.related)
                    .nth(slot);
                let Some(place) = place else { continue };
                let mut fragments = place.capture(&captured);
                if finding.primary.file != path
                    && let Ok(fragments) = &mut fragments
                {
                    for fragment in fragments {
                        fragment.path = Some((options.display)(&path));
                        fragment.source = "related".into();
                    }
                }
                slots.insert((rule, number, slot), fragments);
                if slot == 0 {
                    owned.push((rule, number, place.start()));
                }
            }
            if let Some(file) = files.get_mut(&own)
                && (!owned.is_empty()
                    || (!file.protected.is_empty() && source.contains("omnicaliber-disable")))
            {
                let ids: Vec<_> = evaluations.iter().map(|item| &item.rule.id).collect();
                for (rule, number, start) in
                    self.hidden(&path, source, &ids, &owned, file, cancel).await
                {
                    hidden.insert((rule, number));
                    file.hidden.push((rule, start));
                }
            }
        }
        let mut quoted = HashMap::new();
        for (rule, evaluation) in evaluations.iter().enumerate() {
            for (number, finding) in evaluation.findings.iter().enumerate() {
                if hidden.contains(&(rule, number)) {
                    continue;
                }
                let fragments = (0..=finding.related.len())
                    .map(|slot| {
                        slots
                            .remove(&(rule, number, slot))
                            .unwrap_or_else(|| Err("missing evidence".into()))
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map(|fragments| fragments.into_iter().flatten().collect());
                quoted.insert((rule, number), fragments);
            }
        }
        Ok(quoted)
    }

    /// Read a file again, and check that it's the one whose facts were compared.
    fn quoted_text(
        &self,
        path: &Path,
        known: Option<&Snapshot>,
        options: &FileSetOptions<'_>,
    ) -> Result<Arc<[u8]>, String> {
        let text = match options.texts.get(path) {
            Some(text) => text,
            None => self.read_text(path)?,
        };
        match known {
            Some(known) if *known == Snapshot::new(&text) => Ok(text),
            Some(_) => Err("the file changed while the rule ran; run the check again".into()),
            None => Err("a finding names a file that the host couldn't read".into()),
        }
    }

    /// The findings of one file that its directives hide. Mistakes in the directives are
    /// recorded for the file.
    async fn hidden(
        &self,
        path: &Path,
        source: &str,
        ids: &[&RuleId],
        owned: &[(usize, usize, usize)],
        file: &mut MemberFile,
        cancel: &Cancellation,
    ) -> Vec<(usize, usize, usize)> {
        // A file that no built-in reader knows has no comment syntax to read.
        let Ok(format) = self.configuration().format(None, Some(path)) else {
            return Vec::new();
        };
        let services = HostServices {
            plugins: Some(self),
            ..HostServices::default()
        };
        let text = Text::new(source);
        let mut artifact = capture::begin(&text, &[]);
        let comments = match source_text::comments(format, source, services, cancel).await {
            Ok(comments) => comments.all(),
            Err(error) => {
                artifact.fail(Failure::stage(FailureSubject::Comments, error));
                file.comments = Some(capture::finish(artifact, false));
                return Vec::new();
            }
        };
        let protected = file.protected.iter().map(|index| ids[*index].as_str());
        let suppressions = Suppressions::from_comments(&text, comments).protect(protected);
        let forbidden = CheckSink::new(&text, &mut artifact).forbidden(&suppressions);
        let known = self.known_rules();
        let mistakes = capture::directive_errors(&text, suppressions.errors(Some(&known)));
        if forbidden || !mistakes.is_empty() {
            let mut sink = CheckSink::new(&text, &mut artifact);
            for mistake in mistakes {
                sink.error(mistake);
            }
            file.comments = Some(capture::finish(artifact, false));
        }
        owned
            .iter()
            .filter(|(rule, _, start)| suppressions.suppressed(&text, ids[*rule].as_str(), *start))
            .copied()
            .collect()
    }

    fn record(
        &self,
        evaluation: Evaluation<'_>,
        options: &FileSetOptions<'_>,
        identity: String,
    ) -> FileSetRecord {
        let Evaluation {
            rule,
            mut sets,
            failures,
            ..
        } = evaluation;
        let configured = self
            .settings()
            .rules
            .get(rule.id.as_str())
            .and_then(|settings| settings.sets.as_ref());
        FileSetRecord {
            identity,
            comparison: evaluation.comparison,
            comparison_errors: evaluation.comparison_errors,
            suppressed: evaluation.suppressed,
            withheld: evaluation.withheld,
            worker_targets: evaluation.worker_targets,
            examined_files: evaluation.examined_files,
            rule: rule.id.clone(),
            sets: rule
                .sets
                .iter()
                .map(|(name, set)| {
                    let results = sets.remove(name.as_str()).unwrap_or_default();
                    let read = results.iter().all(Option::is_some);
                    let members: Vec<_> = set
                        .members
                        .iter()
                        .zip(results)
                        .map(|(member, result)| FileSetMember {
                            collection: result
                                .as_ref()
                                .and_then(|r| r.collected.as_ref().ok())
                                .map(|c| c.evidence.clone()),
                            path: (options.display)(&member.absolute),
                            collection_errors: result
                                .as_ref()
                                .map(MemberResult::collection_errors)
                                .unwrap_or_default(),
                            error: result
                                .as_ref()
                                .map_or_else(|| member.problem.clone(), MemberResult::error),
                            snapshot: result.and_then(|result| result.snapshot),
                        })
                        .collect();
                    let unlisted: Vec<_> = set
                        .gaps
                        .iter()
                        .map(|gap| FileSetMember {
                            collection: None,
                            path: (options.display)(&gap.absolute),
                            collection_errors: Vec::new(),
                            snapshot: None,
                            error: Some(gap.reason.clone()),
                        })
                        .collect();
                    let members = FileSetMembers {
                        files: set.patterns(),
                        exclude: configured
                            .and_then(|sets| sets.0.get(name))
                            .and_then(|set| {
                                self.configuration().plugins().inventory(name, set).ok()
                            })
                            .map_or_else(Vec::new, |set| set.exclude.clone()),
                        complete: rule.problem.is_none()
                            && read
                            && unlisted.is_empty()
                            && members.iter().all(|member| member.error.is_none()),
                        members,
                        unlisted,
                    };
                    (name.clone(), members)
                })
                .collect(),
            failures,
        }
    }
}

impl Evaluation<'_> {
    fn record_examined_files(
        &mut self,
        mut paths: BTreeSet<String>,
        options: &FileSetOptions<'_>,
        failures: &mut Vec<String>,
    ) {
        if paths.is_empty() {
            return;
        }
        if self.worker_targets.unwrap_or_default() == 0 {
            failures.push("examined_files requires positive targets_examined".into());
        }
        for member in self.rule.sets.values().flat_map(|set| &set.members) {
            if paths.remove(&member.path) {
                self.examined_files
                    .insert((options.display)(&member.absolute));
            }
        }
        if let Some(unknown) = paths.first() {
            failures.push(format!("examined_files names unknown member {unknown:?}"));
        }
    }

    /// Resolve the files and facts that a finding names.
    fn place(&self, finding: protocol::SetFinding) -> Result<Pending, String> {
        let primary = match finding.primary {
            SetFindingPrimary::FactReference(fact) => self.fact(&fact)?,
            SetFindingPrimary::FileReference(file) => self.file(&file)?,
        };
        let mut related: Vec<Place> = Vec::new();
        for item in finding.related {
            let place = match item {
                SetFindingRelatedItem::FactReference(fact) => self.fact(&fact)?,
                SetFindingRelatedItem::FileReference(file) => self.file(&file)?,
            };
            if place != primary && !related.contains(&place) {
                related.push(place);
            }
        }
        Ok(Pending {
            subject: finding.subject,
            code: finding.code,
            message: finding.message,
            primary,
            related,
        })
    }

    fn fact(&self, reference: &protocol::FactReference) -> Result<Place, String> {
        let set = reference.set.as_str();
        let listed = self
            .rule
            .sets
            .get(set)
            .ok_or_else(|| format!("unknown set {set:?}"))?;
        let position = listed
            .members
            .iter()
            .position(|member| member.path == reference.path)
            .ok_or_else(|| format!("set {set} has no file {:?}", reference.path))?;
        let fact = self.sets[set][position]
            .as_ref()
            .and_then(|result| result.collected.as_ref().ok())
            .and_then(|collected| {
                let index = usize::try_from(reference.index).ok()?;
                collected.facts.get(index)
            })
            .ok_or_else(|| format!("{} has no fact {}", reference.path, reference.index))?;
        Ok(Place {
            file: listed.members[position].absolute.clone(),
            spans: fact.spans.clone(),
            separators: fact.separators.clone(),
        })
    }

    fn file(&self, reference: &protocol::FileReference) -> Result<Place, String> {
        let mut known = false;
        for (name, set) in &self.rule.sets {
            for (member, result) in set.members.iter().zip(&self.sets[name.as_str()]) {
                if member.path != reference.path {
                    continue;
                }
                known = true;
                if result
                    .as_ref()
                    .is_some_and(|result| result.snapshot.is_some())
                {
                    return Ok(Place {
                        file: member.absolute.clone(),
                        spans: None,
                        separators: Vec::new(),
                    });
                }
            }
        }
        Err(if known {
            format!("the host couldn't read {}", reference.path)
        } else {
            format!("no set has the file {:?}", reference.path)
        })
    }
}

fn comparison_evidence(comparison: &Comparison) -> serde_json::Value {
    serde_json::json!({
        "dependencies": comparison.dependencies,
        "subjects": comparison.subjects,
        "subject_dependencies": comparison.subject_dependencies,
    })
}

/// The compare request's sets. Every file is listed, also without a fact.
fn wire_sets(
    evaluation: &Evaluation<'_>,
    incomplete: &BTreeMap<String, String>,
) -> BTreeMap<String, protocol::CollectedSet> {
    evaluation
        .rule
        .sets
        .iter()
        .map(|(name, set)| {
            let files = set
                .members
                .iter()
                .zip(&evaluation.sets[name.as_str()])
                .map(|(member, result)| {
                    let reason = result
                        .as_ref()
                        .map_or_else(|| Some("not read".into()), MemberResult::error);
                    let facts = result
                        .as_ref()
                        .and_then(|result| result.collected.as_ref().ok())
                        .map_or_else(Vec::new, |collected| {
                            let facts = collected.facts.iter();
                            facts.map(|fact| fact.value.clone()).collect()
                        });
                    protocol::CollectedFile {
                        path: member.path.clone(),
                        status: if reason.is_some() {
                            protocol::CollectedFileStatus::Failed
                        } else {
                            protocol::CollectedFileStatus::Collected
                        },
                        reason,
                        facts,
                    }
                })
                .collect();
            let set = protocol::CollectedSet {
                complete: !incomplete.contains_key(name),
                files,
            };
            (name.clone(), set)
        })
        .collect()
}

impl FileSetRun {
    /// The rules' records, to merge with the reports of the run's files.
    #[must_use]
    pub(super) fn report(&self) -> RunReport {
        RunReport::of_file_sets(self.records.clone(), self.planning)
    }

    fn key(&self, path: &Path) -> Option<PathBuf> {
        let own = member_key(path, self.inline);
        if self.files.contains_key(&own) {
            return Some(own);
        }
        if self.inline {
            return None;
        }
        self.targets.get(&path.canonicalize().ok()?).cloned()
    }

    /// Files with something to report that `checked` doesn't include, in path order.
    #[must_use]
    pub(super) fn unchecked(&self, checked: &[PathBuf]) -> Vec<PathBuf> {
        let checked: HashSet<_> = checked.iter().filter_map(|path| self.key(path)).collect();
        let mut files: Vec<_> = self
            .files
            .iter()
            .filter(|(own, file)| {
                !checked.contains(*own) && (!file.findings.is_empty() || file.comments.is_some())
            })
            .map(|(_, file)| file.absolute.clone())
            .collect();
        files.sort();
        files
    }

    /// One file's findings and what its directives did. Pass the result to the file's
    /// own checks. `text` is what those checks read, if that can differ from what the
    /// rules read. The rules that read another text then fail here, because their
    /// positions don't fit this one.
    ///
    /// # Errors
    /// Reports a path that the configuration can't resolve.
    pub(super) fn file(
        &self,
        host: &Host,
        path: &Path,
        text: Option<&[u8]>,
    ) -> Result<FileSetResult, String> {
        let config = host.file_settings(Some(path))?;
        let enabled = |index: usize| config.enables(self.rules[index].id.as_str());
        let name = |index: usize| self.rules[index].id.to_string();
        let Some(file) = self.key(path).and_then(|key| self.files.get(&key)) else {
            // No finding can be here, so a directive that names a rule is out of use.
            return Ok(FileSetResult {
                report: RunReport::new(Vec::new(), false),
                directives: OtherStage {
                    completed: (0..self.rules.len())
                        .filter(|index| self.rules[*index].complete && enabled(*index))
                        .map(name)
                        .collect(),
                    ..OtherStage::default()
                },
            });
        };
        let selected: Vec<_> = file
            .rules
            .iter()
            .copied()
            .filter(|index| enabled(*index))
            .collect();
        let identities: Identities = selected
            .iter()
            .map(|index| &self.rules[*index])
            .map(|rule| (rule.id.clone(), rule.identity.clone()))
            .collect();
        let mut artifact = ArtifactAccumulator::new(
            "<input>".into(),
            "file-set-rule",
            identities.keys().cloned().collect(),
        )
        .with_identities(identities)
        .with_finding_policy(config.finding_policy(&host.registry));
        if let (Some(text), Some(snapshot)) = (text, &file.snapshot)
            && Snapshot::new(text) != *snapshot
        {
            let mut directives = OtherStage::default();
            for index in &selected {
                let id = &self.rules[*index].id;
                artifact.fail(Failure::rule(id.clone(), OTHER_TEXT.to_owned()));
                directives.failed.push(id.to_string());
            }
            return Ok(FileSetResult {
                report: RunReport::new(vec![artifact.finish()], self.planning),
                directives,
            });
        }
        if let Some(snapshot) = &file.snapshot {
            artifact.capture_snapshot(snapshot.clone());
        }
        for index in &selected {
            let rule = &self.rules[*index];
            let findings = file
                .findings
                .iter()
                .filter(|(owner, _)| owner == index)
                .map(|(_, finding)| finding.clone());
            if rule.complete {
                artifact.record(&rule.id, findings.map(Ok));
            } else {
                artifact.record_incomplete(&rule.id, findings);
            }
        }
        let mut report = RunReport::new(vec![artifact.finish()], self.planning);
        if let Some(comments) = &file.comments {
            report = report.combine(comments.clone());
        }
        Ok(FileSetResult {
            report,
            directives: self.directives(host, path, file, &selected),
        })
    }

    fn directives(
        &self,
        host: &Host,
        path: &Path,
        file: &MemberFile,
        selected: &[usize],
    ) -> OtherStage {
        let judged = host
            .configuration()
            .format(None, Some(path))
            .is_ok_and(source_text::view_reads_directives);
        let mut stage = OtherStage::default();
        for index in selected {
            if judged && file.protected.contains(index) {
                stage.protected.insert(self.rules[*index].id.to_string());
            }
            let rule = &self.rules[*index];
            let hidden: Vec<_> = file
                .hidden
                .iter()
                .filter(|(owner, _)| owner == index)
                .map(|(_, start)| (rule.id.to_string(), *start))
                .collect();
            if !rule.complete {
                stage.failed.push(rule.id.to_string());
            } else if judged {
                stage.completed.push(rule.id.to_string());
                stage.suppressed.extend(hidden);
            } else if !hidden.is_empty() {
                // As for source-text rules, the view judges such a directive against its
                // own comment, so leave a bare one that was used here.
                stage.failed.push(rule.id.to_string());
            }
        }
        stage
    }
}

#[test]
fn overlapping_preview_spans_borrow_the_captured_text() {
    let bytes = vec![b'x'; 1024 * 1024];
    let collection = Collected {
        evidence: serde_json::Value::Null,
        errors: Vec::new(),
        facts: (0..1024)
            .map(|id| Fact {
                value: serde_json::json!(id),
                spans: Some(std::iter::once(0..bytes.len()).collect()),
                separators: Vec::new(),
            })
            .collect(),
    };
    let (facts, errors) = preview_occurrences(collection, Some(&bytes), true);
    assert_eq!(errors, Vec::<String>::new());
    assert_eq!(facts.len(), 1024);
    for fact in facts {
        assert!(
            fact.spans.is_some_and(|spans| spans.len() == 1
                && std::ptr::eq(spans[0].source.as_bytes(), bytes.as_slice()))
        );
    }
}
