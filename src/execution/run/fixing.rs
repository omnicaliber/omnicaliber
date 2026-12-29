//! Fixes every file of a run before it checks any (ADRs 0019 and 0065).
use std::sync::Arc;

use super::{
    FileCheck, Models, ReferenceInputs, Run, RunOutcome, SelectedInput, display_name, read,
    reads_links, stopped,
};
use crate::{
    config::Selected,
    execution::{
        file_type::{self, FileTypes, TypeGate},
        fix::{Session, Step, Stop, Tier},
        run_input::RunInput,
        run_results::{Completion, RunReport},
        views::FileInput,
        worker_stage::WorkerInputs,
    },
    extractors::ConfiguredPrograms,
    plugins::Host,
    rule_services::RuleServices,
    rules::Rule,
    texts::Texts,
};

/// One file's text before and after its fixes.
#[derive(Clone, Debug)]
pub struct FixedFile {
    /// Text before any fix was applied.
    pub original: String,
    /// Text after the last pass.
    pub fixed: String,
    /// Number of passes that changed the text.
    pub passes: usize,
    /// Why the passes stopped. After any reason but [`Stop::Converged`], fixes can
    /// remain.
    pub stop: Stop,
}

impl FixedFile {
    /// Whether applying fixes changed the text.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.original != self.fixed
    }
}

/// What a host does with the files that a run fixes. The run never writes one.
pub trait FixHost {
    /// Called before the run reads `input`, so that a host that writes can tell later
    /// whether another program changed the file.
    ///
    /// # Errors
    /// Says why the file can't be fixed. The run then checks it as it is.
    fn before_read(&mut self, input: &RunInput) -> Result<(), String>;

    /// Called with the text of `input` after its fixes, even if nothing changed.
    ///
    /// # Errors
    /// Says why the fixed text can't be used, such as a failed write. The run then
    /// checks the file on disk, which may differ from the text that it read before.
    fn fixed(&mut self, input: &RunInput, file: FixedFile) -> Result<(), String>;

    /// Whether [`Self::fixed`] writes the file. If it doesn't, two inputs that name one
    /// file each keep their own fixed text.
    fn writes(&self) -> bool;
}

/// What fixing the inputs of a run left for its checks.
#[derive(Default)]
pub(super) struct Fixes {
    /// Why an input wasn't fixed, by its position.
    pub(super) unfixed: Vec<Option<String>>,
    /// The text of each input to check, by its position, if the host doesn't write.
    texts: Vec<Option<Arc<[u8]>>>,
    /// Whether any file may differ from what the run read before.
    changed: bool,
    /// The project inputs, if they can't be read again after the fixes, and why.
    pub(super) lost_references: Option<(RunInput, String)>,
}

impl Run {
    /// Fix each input in turn to a fixed point, then check all of them as
    /// [`Self::check`] does. The checks, and each rule that reads another file of
    /// the run, see the fixed text, whether or not `host` wrote it.
    ///
    /// # Errors
    /// Reports what [`Self::check`] does. If the project inputs can't be read again
    /// after the fixes, the report has that failure beside the other results.
    pub async fn fix(
        self,
        tier: Tier,
        host: &mut impl FixHost,
        on_file: impl FnMut(Option<&RunInput>, &mut RunReport) -> Result<(), String>,
    ) -> Result<RunOutcome, String> {
        // Two inputs can name one file. Each is fixed from the text that the host knows,
        // and not from what the run made of it.
        let supplied = self.texts.snapshot();
        let run = Arc::new(self);
        let mut fixes = Fixes::default();
        for index in 0..run.inputs.len() {
            if let Some(snapshot) = &run.inputs[index].fixed {
                fixes.texts.push(Some(Arc::clone(snapshot)));
                fixes.unfixed.push(None);
                continue;
            }
            let result = run.fix_input(index, tier, &supplied, host, &mut fixes.changed);
            let (text, reason) = match result.await {
                Ok(text) => (text, None),
                // The shared text may be what another name of the file got.
                Err(reason) if !host.writes() => {
                    (run.original(index, &supplied).await, Some(reason))
                }
                Err(reason) => (None, Some(reason)),
            };
            fixes.texts.push(text);
            fixes.unfixed.push(reason);
        }
        // A fix can change a heading or a record's front matter.
        let references = if fixes.changed && !run.cancel.cancelled() {
            run.read_references().await
        } else {
            None
        };
        // Every pass has finished, so nothing else holds the run.
        let mut run = Arc::into_inner(run).ok_or("the run is still fixing a file")?;
        match references {
            None => {}
            Some(Ok(references)) => run.references = Some(Ok(references)),
            Some(Err((input, error))) => {
                // The old ones name headings that may be gone.
                run.references = Some(Err(error.clone()));
                fixes.lost_references = Some((input, error));
            }
        }
        for (selected, text) in run.inputs.iter_mut().zip(std::mem::take(&mut fixes.texts)) {
            selected.fixed = text;
        }
        run.report(fixes, on_file).await
    }

    /// The text of a named input before any fix, or nothing if it can't be read. Its
    /// check then says why.
    async fn original(self: &Arc<Self>, index: usize, supplied: &Texts) -> Option<Arc<[u8]>> {
        let path = self.inputs[index].input.path()?;
        if let Some(text) = supplied.get(path) {
            return Some(text);
        }
        let run = Arc::clone(self);
        let bytes = tokio::task::spawn_blocking(move || read(&run.inputs[index].input));
        bytes.await.ok()?.ok().map(Arc::from)
    }

    /// Read the project inputs again, if the run has any. It can read many files, so it
    /// happens on another thread.
    async fn read_references(
        self: &Arc<Self>,
    ) -> Option<Result<ReferenceInputs, (RunInput, String)>> {
        let path = self.project_inputs.clone()?;
        let key = display_name(&self.base, &path);
        let input = RunInput::File {
            base: self.base.clone(),
            absolute: path.clone(),
            display: key.clone(),
            key,
        };
        let run = Arc::clone(self);
        let read = tokio::task::spawn_blocking(move || {
            ReferenceInputs::read(&path, run.host.configuration(), &run.reads, &run.texts)
        });
        let read = read.await.unwrap_or_else(|error| Err(stopped(error)));
        Some(read.map_err(|error| (input, error)))
    }

    /// Fix one input and hand it to `host`. An input that the run won't fix, such as one
    /// with an unknown format or no rule that can check it, is left to its check, which
    /// says why. Return the fixed text if the host didn't write it.
    async fn fix_input(
        self: &Arc<Self>,
        index: usize,
        tier: Tier,
        supplied: &Texts,
        host: &mut impl FixHost,
        files_changed: &mut bool,
    ) -> Result<Option<Arc<[u8]>>, String> {
        let SelectedInput {
            input,
            rules,
            rejected,
            ..
        } = &self.inputs[index];
        if self.cancel.cancelled()
            || rejected.is_some()
            || self.inputs[index].format.is_err()
            || rules.all_skipped()
        {
            return Ok(None);
        }
        let path = input.path().ok_or("only a named file can be fixed")?;
        host.before_read(input)?;
        // Built-in rules never yield, so on this thread they would keep the caller from
        // noticing an interrupt.
        let fixed = {
            let (run, supplied) = (Arc::clone(self), supplied.clone());
            let runtime = tokio::runtime::Handle::current();
            tokio::task::spawn_blocking(move || {
                runtime.block_on(run.fixed(&run.inputs[index], tier, &supplied))
            })
            .await
            .unwrap_or_else(|error| Err(stopped(error)))
        };
        if self.cancel.cancelled() {
            return Ok(None);
        }
        let fixed = fixed?;
        let changed = fixed.changed();
        let text: Arc<[u8]> = fixed.fixed.clone().into_bytes().into();
        let used = host.fixed(input, fixed);
        match used {
            Ok(()) => self.texts.insert(path, Arc::clone(&text)),
            Err(_) => self.texts.remove(path),
        }
        if changed || used.is_err() {
            self.host.refresh_sources();
            self.checkout.refresh();
            *files_changed = true;
        }
        used.map(|()| (!host.writes()).then_some(text))
    }

    /// Apply the fixes of one file's rules until none is left, without writing.
    ///
    /// Each pass runs the rules again on the new text. Only rules that use no service
    /// run here: model rules offer no fix, so repeating them would only cost money. The
    /// check of the fixed text runs them all.
    async fn fixed(
        &self,
        SelectedInput {
            input,
            rules,
            format,
            ..
        }: &SelectedInput,
        tier: Tier,
        supplied: &Texts,
    ) -> Result<FixedFile, String> {
        let format = format.clone()?;
        let bytes = match input.path().and_then(|path| supplied.get(path)) {
            Some(text) => text.to_vec(),
            None => read(input)?,
        };
        let original =
            String::from_utf8(bytes).map_err(|error| format!("{}: {error}", input.display()))?;
        // Classify once, because a pass rarely changes what kind of file this is. The
        // check classifies the fixed text again, and reports the rules that fail here.
        let models = self.models.for_file(input);
        let rules = repeatable(&self.host, rules)?;
        let types = FileTypes {
            config: self.host.configuration(),
            path: input.path(),
            gate: None,
        };
        let content = FileInput::Bytes(original.as_bytes());
        let services = self.services(&models);
        let mut rules = file_type::type_gate(types, format, content, &rules, services)
            .await?
            .narrow(&rules);
        let no_models = Models::default();
        let admitted = TypeGate::default();
        let mut source = original.clone();
        let mut session = Session::new(&source);
        let stop = loop {
            if self.cancel.cancelled() {
                return Err("cancelled".into());
            }
            let pass = FileCheck {
                input,
                format,
                content: FileInput::Bytes(source.as_bytes()),
                rules: &rules,
                workers: WorkerInputs {
                    rules: &rules.workers,
                    path: input.path(),
                    admission: None,
                    planning: false,
                },
                gate: Some(&admitted),
                file_sets: None,
            };
            let report = self.lint(pass, &no_models).await?;
            if leave_out_failed_links(&mut rules, &report) {
                continue;
            }
            match session
                .step_report(&source, &report, tier)
                .map_err(|error| format!("{}: {error}", input.display()))?
            {
                Step::Applied(next) => source = next,
                Step::Done(stop) => break stop,
            }
        };
        Ok(FixedFile {
            original,
            fixed: source,
            passes: session.passes(),
            stop,
        })
    }
}

/// The rules to repeat on each pass: those that need no service and can start here. The
/// others are left out, so that a directive that they use stays.
fn repeatable(host: &Host, rules: &Selected) -> Result<Selected, String> {
    let blocked = matches!(host.programs(), ConfiguredPrograms::Blocked { .. });
    let alone = |services: RuleServices| services.missing_from(RuleServices::NONE).is_empty();
    let mut kept = Selected {
        left_out: rules.left_out.clone(),
        unread_is_reported: rules.unread_is_reported,
        ..Selected::default()
    };
    for rule in &rules.builtin {
        if alone(rule.metadata().services()) {
            kept.builtin.push(rule.clone());
        } else {
            kept.still_needs_view_of(rule);
            kept.left_out.push(rule.rule_id().clone());
        }
    }
    for rule in &rules.workers {
        if !blocked && alone(host.services(rule)?) {
            kept.workers.push(rule.clone());
        } else {
            kept.left_out.push(rule.id().clone());
        }
    }
    // Rules that compare files offer no fix.
    let file_sets = rules.file_sets.iter().map(|rule| rule.id().clone());
    kept.left_out.extend(file_sets);
    Ok(kept)
}

/// Leave out the linked-source rules that failed in `report`, for example on an
/// unreadable target, and say whether there were any. They offer no fix, so the other
/// rules can go on without them. The check of the fixed text reports the failure.
fn leave_out_failed_links(rules: &mut Selected, report: &RunReport) -> bool {
    if report.completion() == Completion::Complete {
        return false;
    }
    let completed = |rule: &Rule| {
        let mut artifacts = report.artifacts().iter();
        artifacts.any(|artifact| artifact.completed().contains(rule.rule_id()))
    };
    let before = rules.left_out.len();
    let Selected {
        builtin, left_out, ..
    } = rules;
    builtin.retain(|rule| {
        let failed = reads_links(rule) && !completed(rule);
        if failed {
            left_out.push(rule.rule_id().clone());
        }
        !failed
    });
    left_out.len() > before
}
