//! Decides which of the configured rules run on one input, for hosts that leave out the
//! rules that can't check it. They all ask here, so they can't disagree. The SDK's
//! `check_file` fails such a rule instead, and doesn't use this.
use super::{
    file_sets::NO_MEMBERS,
    run_input::RunInput,
    views::{self, Inapplicable},
};
use crate::{
    config::{PathSelection, Selected},
    formats::Format,
    plugins::{FileSetRule, Host},
    rule_id::RuleId,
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

impl Host {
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
            &mut self.configuration().plan_selections(selected, false),
            file_sets,
            without_members,
        )
    }

    pub(super) fn plan_target(
        &self,
        input: &RunInput,
        select: &mut impl FnMut(Option<&std::path::Path>) -> Result<PathSelection, String>,
        file_sets: &[FileSetRule],
        without_members: &[RuleId],
    ) -> Result<TargetRules, String> {
        let config = self.configuration();
        let path = input.path();
        let format = config.format(self.named_format.as_deref(), path);
        if format.is_err() && path.is_some_and(|path| file_sets.iter().any(|rule| rule.holds(path)))
        {
            return Ok(TargetRules::MemberOnly);
        }
        let PathSelection {
            mut rules,
            fields,
            disabled,
        } = select(path)?;
        let format = match format {
            Ok(format) => format,
            Err(error) => return Ok(TargetRules::Unreadable(error, rules.ids())),
        };
        let mut skipped = views::inapplicable(format, path, &rules.builtin, fields)?;
        skipped.extend(disabled.into_iter().map(|rule| Inapplicable {
            rule,
            reason: "disabled or unconfigured for this path".into(),
        }));
        for rule in &rules.workers {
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
