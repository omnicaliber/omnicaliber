//! Decides which of the configured rules run on one input, for hosts that leave out the
//! rules that can't check it. They all ask here, so they can't disagree. The SDK's
//! `check_file` fails such a rule instead, and doesn't use this.
use super::{
    file_sets::NO_MEMBERS,
    run::linked_files::Checkout,
    run_input::RunInput,
    views::{self, Inapplicable},
};
use crate::{
    config::{PathSelection, ScopedConfig, Selected},
    formats::Format,
    plugins::{FileSetRule, Host},
    rule_id::RuleId,
    rules::Rule,
};

/// What a run does with one input.
pub enum TargetRules {
    /// Check the input itself.
    Check(CheckRules),
    /// Leave the input to the file-set rules. Its extension is unknown, so nothing
    /// else can read it, but it's a member of one of their sets.
    MemberOnly,
    /// Fail the input: no format reads it. Holds the reason and intended rule IDs.
    Unreadable(String, Vec<String>),
}

/// The rules for an input that the run checks itself.
pub struct CheckRules {
    /// How to read the input.
    pub format: Format,
    /// The rules that can check it.
    pub rules: Selected,
    /// The rules that can't.
    pub skipped: Vec<Inapplicable>,
}

fn text_owners<'a>(
    checkout: &'a Checkout,
    input: &RunInput,
    rules: &Selected,
    eligible: bool,
) -> impl Fn(&Rule) -> bool + use<'a> {
    let reader = input
        .path()
        .filter(|_| {
            eligible
                && rules
                    .builtin
                    .iter()
                    .any(|rule| !rule.text_inputs().is_empty())
        })
        // A path outside this checkout cannot claim a rule-local reader.
        .and_then(|path| checkout.reader(path, input.display(), Format::Text).ok());
    move |rule| {
        reader.as_ref().is_some_and(|reader| {
            rule.text_inputs()
                .iter()
                .any(|name| name == reader.inputs().path)
        })
    }
}

impl ScopedConfig {
    /// Match explicit files against the selected rules' exact text inputs.
    /// Reuse the checkout and effective rules across a batch of paths.
    ///
    /// # Errors
    /// The predicate reports invalid path overrides or rule options.
    pub fn text_input_filter<'a>(
        &'a self,
        cwd: &'a std::path::Path,
        selected: &'a [String],
    ) -> impl FnMut(&std::path::Path) -> Result<bool, String> + 'a {
        let checkout = Checkout::new(cwd.to_owned());
        let mut select = self.plan_selections(selected, true);
        move |path| {
            let input = RunInput::file(cwd, path);
            let rules = select(input.path())?.rules;
            Ok(rules
                .builtin
                .iter()
                .any(text_owners(&checkout, &input, &rules, true)))
        }
    }
}

impl Host {
    pub(super) fn planning_checkout(&self, inputs: &[RunInput]) -> Checkout {
        let start = inputs
            .iter()
            .find_map(RunInput::base)
            .unwrap_or(self.configuration().root());
        Checkout::new(start.to_owned()).with_texts(self.texts())
    }

    /// Decide which rules run on `input`. `selected` restricts them, unless it's empty.
    /// `file_sets` holds the file-set rules that the run needs, and `without_members`
    /// those that have none of the run's inputs. This reads no file content.
    ///
    /// # Errors
    /// Rejects an invalid selection, a rule whose `derivations` name a route from the
    /// input's format that can't run, and a worker rule that its named `sources` or
    /// `adapters` can't supply.
    pub fn target_rules(
        &self,
        input: &RunInput,
        selected: &[String],
        file_sets: &[FileSetRule],
        without_members: &[RuleId],
    ) -> Result<TargetRules, String> {
        self.plan_target(
            input,
            &self.planning_checkout(std::slice::from_ref(input)),
            &mut self.configuration().plan_selections(selected, false),
            file_sets,
            without_members,
        )
    }

    pub(super) fn unrecognized(&self, path: &std::path::Path) -> bool {
        let extension = path.extension().and_then(|ext| ext.to_str());
        Format::from_path(path).is_none()
            && !extension.is_some_and(|ext| {
                self.configuration()
                    .format_extensions()
                    .any(|known| known.eq_ignore_ascii_case(ext))
            })
    }

    pub(super) fn plan_target(
        &self,
        input: &RunInput,
        checkout: &Checkout,
        select: &mut impl FnMut(Option<&std::path::Path>) -> Result<PathSelection, String>,
        file_sets: &[FileSetRule],
        without_members: &[RuleId],
    ) -> Result<TargetRules, String> {
        let config = self.configuration();
        let path = input.path();
        let format = config.format(self.named_format.as_deref(), path);
        let PathSelection {
            mut rules,
            fields,
            disabled,
        } = select(path)?;
        let owns = text_owners(
            checkout,
            input,
            &rules,
            matches!(format, Err(_) | Ok(Format::Text | Format::Configured(_))),
        );
        let fallback = format.is_err()
            && self.named_format.is_none()
            && path.is_some_and(|path| self.unrecognized(path))
            && rules.builtin.iter().any(&owns);
        let format = match format {
            Ok(format) => format,
            Err(_) if fallback => Format::Text,
            Err(_) if path.is_some_and(|path| file_sets.iter().any(|rule| rule.holds(path))) => {
                return Ok(TargetRules::MemberOnly);
            }
            Err(error) => return Ok(TargetRules::Unreadable(error, rules.ids())),
        };
        let mut skipped = if fallback {
            let mut skipped = Vec::new();
            for rule in rules
                .builtin
                .iter()
                .filter(|rule| !owns(rule))
                .map(Rule::rule_id)
                .chain(rules.workers.iter().map(crate::config::WorkerRule::id))
            {
                skipped.push(Inapplicable {
                    rule: rule.clone(),
                    reason: "only explicitly configured text inputs apply".into(),
                });
            }
            skipped
        } else {
            let mut skipped = views::inapplicable(format, path, &rules.builtin, fields)?;
            skipped.retain(|skip| {
                !rules
                    .builtin
                    .iter()
                    .any(|rule| rule.rule_id() == &skip.rule && owns(rule))
            });
            skipped
        };
        skipped.extend(disabled.into_iter().map(|rule| Inapplicable {
            rule,
            reason: "disabled or unconfigured for this path".into(),
        }));
        for rule in rules.workers.iter().filter(|_| !fallback) {
            if let Some(reason) = self.worker_rejection(path, rule.id())? {
                skipped.push(Inapplicable {
                    rule: rule.id().clone(),
                    reason,
                });
            }
        }
        // An idle file-set rule says nothing about this file. Counting it would make
        // the file's result depend on the run's other files.
        rules.unread_is_reported = !skipped.is_empty();
        let idle = rules.file_sets.iter().map(crate::config::WorkerRule::id);
        skipped.extend(
            idle.filter(|id| without_members.contains(id))
                .map(|id| Inapplicable {
                    rule: id.clone(),
                    reason: NO_MEMBERS.into(),
                }),
        );
        let kept = |id: &RuleId| !skipped.iter().any(|skip| skip.rule == *id);
        rules.builtin.retain(|rule| kept(rule.rule_id()));
        rules.workers.retain(|rule| kept(rule.id()));
        rules.file_sets.retain(|rule| kept(rule.id()));
        Ok(TargetRules::Check(CheckRules {
            format,
            rules,
            skipped,
        }))
    }
}
