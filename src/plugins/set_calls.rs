//! Sends the files and facts of a file-set rule to its plugin (ADR 0064).
use super::{
    Cancellation, Host, adapters::check_each, dependencies::fingerprint, file_sets::FileSet,
    local_name, protocol, requests,
};
use crate::{
    artifacts::{evidence::Snapshot, prose::ProseView},
    config::plugins::DocumentInputs,
    formats::Format,
    rule_id::RuleId,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

// Native bindings run first. Keep only their responses for later aliases and
// file-set consumers. Each consumer still validates and locates its own facts.
type Response = Result<Value, String>;

#[derive(Default)]
pub(super) struct ReferenceCollections(std::sync::Mutex<BTreeMap<String, Response>>);

impl ReferenceCollections {
    pub(super) fn clear(&self) {
        self.responses().clear();
    }

    fn responses(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Response>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// One file of a set, with the inputs that the set requires.
pub(crate) struct CollectInput<'a> {
    /// Captured bytes for a file-set member with complete input projections.
    pub(crate) cache_source: Option<&'a [u8]>,
    pub(crate) native_reference: bool,
    pub(crate) view: Option<&'a super::semantic_views::ResolvedView>,
    pub(crate) set: &'a str,
    /// The file's path from the configuration's directory.
    pub(crate) path: &'a str,
    pub(crate) snapshot: &'a Snapshot,
    pub(crate) source: Option<&'a str>,
    pub(crate) prose: Option<&'a ProseView>,
    pub(crate) markdown_tree: Option<&'a [protocol::MarkdownNode]>,
    pub(crate) declarations: Option<&'a protocol::Declarations>,
    pub(crate) references: Option<&'a protocol::FileReferences>,
    pub(crate) data: Option<&'a protocol::ParsedData>,
    pub(crate) front_matter: Option<&'a protocol::FrontMatter>,
}

type Collection<T> = (
    Vec<Result<T, String>>,
    Vec<String>,
    Option<protocol::DependencyDeclaration>,
);

// Invalid evidence makes a stage incomplete. Keep independently grounded facts and findings.
fn evidence<T: serde::de::DeserializeOwned>(
    result: &mut Value,
    name: &str,
    errors: &mut Vec<String>,
) -> Option<T> {
    let raw = result.as_object_mut()?.remove(name)?;
    match serde_json::from_value(raw) {
        Ok(value) => Some(value),
        Err(error) => {
            errors.push(format!("invalid {name}: {error}"));
            None
        }
    }
}

/// What a compare step returned. An inner error covers only its own finding.
pub(crate) struct Comparison {
    pub(crate) dependencies: Option<protocol::DependencyDeclaration>,
    pub(crate) subject_dependencies: Option<BTreeMap<String, protocol::DependencyDeclaration>>,
    pub(crate) subjects: Option<Vec<String>>,
    pub(crate) targets_examined: Option<u32>,
    pub(crate) examined_files: BTreeSet<String>,
    pub(crate) findings: Vec<Result<Compared, String>>,
    pub(crate) validation_errors: Vec<String>,
    pub(crate) errors: Vec<String>,
}

/// One finding and the sets that must be complete for it to hold.
pub(crate) struct Compared {
    pub(crate) finding: protocol::SetFinding,
    pub(crate) requires_complete: BTreeSet<String>,
}

fn decode_collection<T>(
    mut result: Value,
    view: Option<&super::semantic_views::ResolvedView>,
    snapshot: &protocol::Snapshot,
    locate: &impl Fn(protocol::Fact) -> Result<T, String>,
) -> Result<Collection<T>, String> {
    let facts =
        take(&mut result, "facts").ok_or("invalid collect result: a facts array is required")?;
    let mut errors = Vec::new();
    let dependencies = evidence(&mut result, "dependencies", &mut errors);
    let rest: protocol::Collected = serde_json::from_value(result)
        .map_err(|error| format!("invalid collect result: {error}"))?;
    let facts = facts
        .into_iter()
        .enumerate()
        .map(|(index, fact)| {
            serde_json::from_value(fact)
                .map_err(|error| error.to_string())
                .and_then(|mut fact: protocol::Fact| {
                    if let Some(view) = view {
                        view.validate_fact(&mut fact, snapshot)?;
                    }
                    locate(fact)
                })
                .map_err(|error| format!("facts[{index}]: {error}"))
        })
        .collect();
    errors.extend(rest.errors);
    Ok((facts, errors, dependencies))
}

impl Host {
    pub(crate) async fn member_declarations(
        &self,
        path: &Path,
        source: &str,
        cache: &mut super::FactCache,
        cancel: &Cancellation,
    ) -> Result<(super::facts::PreparedFacts, protocol::Declarations), String> {
        let captured = cache.sources.primary(path, Some(source))?;
        let prepared = self
            .prepare_declarations(path, &captured, cancel)
            .await?
            .bind_source("primary", &captured)?;
        let protocol::InputCheckRequestInputsValue::Declarations(view) = prepared.to_protocol()?
        else {
            return Err("expected a declaration projection".into());
        };
        Ok((prepared, view))
    }

    /// What a rule reads from the files of one set.
    pub(crate) fn set_inputs(&self, id: &RuleId, set: &str) -> Result<DocumentInputs, String> {
        let collector = self
            .bound_view(id.as_str(), set)
            .map_or(id.as_str(), |v| v.binding.provider.as_str());
        self.rule_definition(collector)?
            .sets
            .get(set)
            .and_then(|set| DocumentInputs::parse_set(&set.requires))
            .ok_or_else(|| format!("{id}: unknown set {set}"))
    }

    /// Why a file's format can't supply `inputs`, if it can't. Document rules skip such
    /// a file. A set that names one can't be complete.
    pub(crate) fn lacks(&self, path: &Path, inputs: DocumentInputs) -> Option<&'static str> {
        let extension = self.extension(path);
        let configured = self.settings().formats.contains_key(&extension);
        let format = Format::from_extension(&extension);
        if inputs.source && !configured && format.is_some_and(|format| !format.is_text()) {
            return Some("needs a text file");
        }
        if (inputs.front_matter || inputs.references)
            && !matches!(format, Some(Format::Markdown | Format::Mdx))
        {
            return Some("needs a Markdown or MDX file");
        }
        if inputs.data && self.data_format(path).is_none() {
            return Some("needs a YAML or JSON file");
        }
        let prose = self.format(path).is_ok()
            && (self.code_format(&extension)
                || format.is_some_and(|format| format.capabilities().contains(&"prose")));
        (inputs.prose && !prose).then_some("needs prose")
    }

    /// Collect the facts of one file. `locate` checks each returned fact, and an inner
    /// error covers only its own fact. The errors are the rule's own.
    pub(crate) async fn collect<T>(
        &self,
        id: &RuleId,
        input: CollectInput<'_>,
        cancellation: &Cancellation,
        locate: impl Fn(protocol::Fact) -> Result<T, String>,
    ) -> Result<Collection<T>, String> {
        let view = input.view;
        let collector = view.map_or(id.as_str(), |v| v.binding.provider.as_str());
        let worker = self.plugins.rule_worker(collector)?;
        let snapshot = protocol::Snapshot::from(input.snapshot);
        let request = protocol::CollectRequest {
            operation: protocol::CollectRequestOperation::Collect,
            protocol: worker.manifest.protocol.into(),
            request: requests::UNNUMBERED,
            export: local_name(collector)?.into(),
            options: match view {
                Some(view) => requests::object(&view.binding.options)?,
                None => self.rule_options(id)?,
            },
            root: self.wire_root()?,
            set: input.set.into(),
            path: input.path.into(),
            snapshot: snapshot.clone(),
            prose: input.prose.map(|prose| protocol::Prose {
                text: prose.text().into(),
                words: prose.words() as u64,
            }),
            source: input.source.map(str::to_owned),
            front_matter: input.front_matter.cloned(),
            data: input.data.cloned(),
            markdown_tree: input.markdown_tree.unwrap_or_default().to_vec(),
            declarations: input.declarations.cloned(),
            references: input.references.cloned(),
        };
        let key = view.filter(|_| input.set == "reference").map(|view| {
            crate::execution::identity::digest(
                "reference-response",
                &json!([view.key, input.path, input.snapshot]),
            )
        });
        let responses = &self.inputs.references;
        let cached = key
            .as_ref()
            .and_then(|key| responses.responses().get(key).cloned());
        let validate = |raw| decode_collection(raw, view, &snapshot, &locate);
        if let Some(result) = cached {
            return validate(result?);
        }
        if let (Some(view), Some(bytes)) = (view, input.cache_source) {
            let diagnostics = self
                .extractors
                .diagnostics
                .as_ref()
                .map(|d| d.for_artifact(input.path));
            if let Some(mut cache) = self.view_cache().cloned()
                && let Ok((settings, revision)) =
                    self.collection_settings(view, &request, cancellation)
            {
                cache.diagnostics = diagnostics;
                return cache
                    .reuse_collection(
                        bytes,
                        &settings,
                        self.call(worker, request, cancellation, None),
                        validate,
                        |(facts, errors, dependencies)| {
                            if !errors.is_empty() || facts.iter().any(Result::is_err) {
                                return Err("incomplete");
                            }
                            if !dependencies.as_ref().is_some_and(|d| d.values.is_empty()) {
                                return Err("unverified_dependencies");
                            }
                            if self.collection_revision(collector, cancellation).as_ref()
                                != Ok(&revision)
                            {
                                return Err("implementation_changed");
                            }
                            Ok(())
                        },
                    )
                    .await;
            }
            if let Some(d) = diagnostics {
                d.view("semantic_view", "bypass", bytes, Value::Null);
            }
        }
        let result = self.call(worker, request, cancellation, None).await;
        if input.native_reference
            && let Some(key) = key
        {
            responses.responses().insert(key, result.clone());
        }
        validate(result?)
    }

    fn collection_revision(
        &self,
        provider: &str,
        cancellation: &Cancellation,
    ) -> Result<String, String> {
        let worker = self.plugins.rule_worker(provider)?;
        let files = worker.rule_files(Some(self.rule_definition(provider)?))?;
        fingerprint(&files, &self.root, cancellation, &self.digests)
    }

    fn collection_settings(
        &self,
        view: &super::semantic_views::ResolvedView,
        request: &protocol::CollectRequest,
        cancellation: &Cancellation,
    ) -> Result<(String, String), String> {
        let provider = &view.binding.provider;
        let worker = self.plugins.rule_worker(provider)?;
        let definition = self.rule_definition(provider)?;
        let revision = self.collection_revision(provider, cancellation)?;
        let manifest = &worker.manifest;
        let facts = json!([
            view.key,
            request,
            worker
                .directory
                .to_str()
                .ok_or("invalid worker directory")?,
            manifest.id,
            manifest.version,
            manifest.command,
            manifest.encoding,
            manifest.component_digest,
            definition,
            manifest.view_schemas,
            revision,
        ]);
        Ok((
            crate::execution::identity::digest("semantic-collection-v1", &facts),
            revision,
        ))
    }

    /// Compare the facts of every set.
    pub(crate) async fn compare(
        &self,
        id: &RuleId,
        sets: BTreeMap<String, protocol::CollectedSet>,
        cancellation: &Cancellation,
    ) -> Result<Comparison, String> {
        let worker = self.plugins.rule_worker(id.as_str())?;
        let names: BTreeSet<String> = sets.keys().cloned().collect();
        let request = protocol::CompareRequest {
            operation: protocol::CompareRequestOperation::Compare,
            protocol: worker.manifest.protocol.into(),
            request: requests::UNNUMBERED,
            export: local_name(id.as_str())?.into(),
            options: self.rule_options(id)?,
            root: self.wire_root()?,
            sets: protocol::RecordCollectedSet(sets.into_iter().collect()),
        };
        let mut result = self.call(worker, request, cancellation, None).await?;
        let findings = take(&mut result, "findings")
            .ok_or("invalid compare result: a findings array is required")?;
        let mut errors = Vec::new();
        let targets_examined = super::adapters::take_count(&mut result, &mut errors);
        let examined_files =
            evidence(&mut result, "examined_files", &mut errors).unwrap_or_default();
        let dependencies = evidence(&mut result, "dependencies", &mut errors);
        let subject_dependencies = evidence(&mut result, "subject_dependencies", &mut errors);
        let subjects = evidence(&mut result, "subjects", &mut errors);
        let rest: protocol::Compared = serde_json::from_value(result)
            .map_err(|error| format!("invalid compare result: {error}"))?;
        let findings = check_each(findings, |value| {
            // An absent list means every set, and an empty one means none.
            let all = value.get("requires_complete").is_none();
            let finding: protocol::SetFinding =
                serde_json::from_value(value).map_err(|error| error.to_string())?;
            let requires_complete: BTreeSet<_> = if all {
                names.clone()
            } else {
                finding.requires_complete.iter().cloned().collect()
            };
            match requires_complete.difference(&names).next() {
                Some(unknown) => Err(format!("requires_complete names unknown set {unknown:?}")),
                None => Ok(Compared {
                    finding,
                    requires_complete,
                }),
            }
        });
        Ok(Comparison {
            dependencies,
            subject_dependencies,
            subjects,
            targets_examined,
            examined_files,
            findings,
            validation_errors: errors,
            errors: rest.errors,
        })
    }

    fn rule_options(&self, id: &RuleId) -> Result<protocol::RecordUnknown, String> {
        let settings = self
            .settings()
            .rules
            .get(id.as_str())
            .ok_or("the rule has no configuration")?;
        requests::object(settings.effective_options())
    }

    /// Revision of the programs that a file-set rule runs, for comparison within one run.
    pub(crate) fn file_set_revision(
        &self,
        id: &RuleId,
        cancellation: &Cancellation,
    ) -> Result<String, String> {
        let mut files = self
            .plugins
            .rule_worker(id.as_str())?
            .rule_files(Some(self.rule_definition(id.as_str())?))?;
        for (_, view) in self.bound_views(id.as_str()) {
            let provider = &view.binding.provider;
            files.extend(
                self.plugins
                    .rule_worker(provider)?
                    .rule_files(Some(self.rule_definition(provider)?))?,
            );
        }
        if self.may_use_adapter(id)? {
            for selection in self.settings().formats.values() {
                files.extend(
                    self.plugins
                        .adapter_worker(&selection.id)?
                        .implementation_files()?,
                );
            }
        }
        fingerprint(&files, &self.root, cancellation, &self.digests)
    }

    pub(crate) fn provider_identity(
        &self,
        view: &super::semantic_views::ResolvedView,
        cancellation: &Cancellation,
    ) -> Result<Value, String> {
        let provider = &view.binding.provider;
        let producer = self.plugins.rule_worker(provider)?;
        let definition = self.rule_definition(provider)?;
        let mut identity = json!({
            "binding": view.key,
            "schema": definition.provides.as_ref().and_then(|cap| producer.manifest.view_schemas.get(cap)),
            "plugin": self.plugin_facts(producer, cancellation),
            "manifest": definition,
        });
        self.record_implementation(&mut identity, producer, Some(definition), cancellation);
        Ok(identity)
    }

    /// What a file-set rule's judgments depend on, for baseline matching. The patterns
    /// count and the files that they match don't, so a new file keeps accepted findings.
    pub(crate) fn file_set_identity(
        &self,
        id: &RuleId,
        cancellation: &Cancellation,
    ) -> Result<String, String> {
        let worker = self.plugins.rule_worker(id.as_str())?;
        let settings = self
            .settings()
            .rules
            .get(id.as_str())
            .ok_or("the rule has no configuration")?;
        let rule = self.rule_definition(id.as_str())?;
        let mut facts = json!({
            "plugin": self.plugin_facts(worker, cancellation),
            "rule": id,
            "manifest": rule,
            "options": settings.effective_options(),
            "sets": settings.sets,
        });
        self.record_implementation(&mut facts, worker, Some(rule), cancellation);
        for (role, view) in self.bound_views(id.as_str()) {
            let identity = self.provider_identity(view, cancellation)?;
            facts["semantic_views"][role] = identity;
        }
        if self.may_use_adapter(id)? {
            let producers: BTreeMap<_, _> = self
                .settings()
                .formats
                .iter()
                .map(|(extension, selection)| {
                    Ok((extension, self.adapter_facts(selection, cancellation)?))
                })
                .collect::<Result<_, String>>()?;
            facts["producers"] = json!(producers);
        }
        Ok(crate::execution::identity::digest(
            "file-set-rule-v1",
            &facts,
        ))
    }

    fn may_use_adapter(&self, id: &RuleId) -> Result<bool, String> {
        for role in self.rule_definition(id.as_str())?.sets.keys() {
            let inputs = self.set_inputs(id, role)?;
            if inputs.prose || inputs.declarations {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl FileSet {
    /// Required patterns followed by optional patterns, as configured.
    pub(crate) fn patterns(&self) -> Vec<String> {
        self.files
            .iter()
            .map(|pattern| pattern.text.clone())
            .collect()
    }
}

/// Take an array out of a result, so that the rest can be checked on its own and an
/// invalid item doesn't hide its siblings.
fn take(result: &mut Value, name: &str) -> Option<Vec<Value>> {
    result
        .get_mut(name)
        .and_then(Value::as_array_mut)
        .map(std::mem::take)
}
