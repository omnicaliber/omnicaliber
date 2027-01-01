---
documentation-type: how-to
title: Add skills to your coding agent
description: Install the OmniCaliber skills in a project and give your agent a task.
---

A skill gives a coding agent instructions for a task.
The coverage skill needs only existing records.
[Install the CLI](/how-to/install/) for skills that run OmniCaliber.
You need Git and Node.js with `npx`.
This example uses the [skills CLI](https://github.com/vercel-labs/skills)
and the [Codex CLI](https://developers.openai.com/codex/skills/).

## Install the skills

1. In your project directory, list the available skills.

   ```sh
   npx skills add omnicaliber/omnicaliber --list
   ```

2. Examine the instructions and scripts for the skills that you want.

3. Save local changes before you replace an installed skill.
   Install the OmniCaliber skills for this project.

   ```sh
   npx skills add omnicaliber/omnicaliber --project --agent codex --skill 'omnicaliber-*'
   ```

To add only the audit skill, replace `'omnicaliber-*'` with `omnicaliber-policy-audit`.
For a different agent, replace `codex` with the agent name, for example `claude-code`.

## Check the installation

List the installed skills.

```sh
npx skills list
```

Start a new Codex CLI session in your project.
Enter `$` to see the available skills.
Make sure that the list includes the skills that you installed.
Enter the skill name and its example request together.

| Skill                       | Example request                                                                                               |
| --------------------------- | ------------------------------------------------------------------------------------------------------------- |
| `$omnicaliber-history`      | Find corrections that occur more than once in the last 50 Git commits. Show examples before you make changes. |
| `$omnicaliber-policy`       | Write and test a rule that requires "invoice" in billing guides. Permit "ticket" in support guides.           |
| `$omnicaliber-policy-audit` | Rank instructions by risk and identify those that are easy to check without changing files.                   |
| `$omnicaliber-regression`   | Record a regression test for this finding and a similar example that should pass.                             |

To test a policy across files, try this request.

> $omnicaliber-regression Check whether our guide and stylesheet agree on
> each documented color. Plan edits before running the rule. Include two
> variables with the same value. Show which tests fail if we compare values
> alone and return the test patch.

The calibration helper needs Python 3.10 or newer.
Use CLI 0.21.0 or later for [glossary batching](/how-to/configure-rules/#limit-a-glossary-check-to-specific-terms).

> $omnicaliber-calibrate Compare glossary batch sizes 1 and 4 on our labeled documents.
> Prepare the suites offline.

To find missing sources before a rebrand, try this request.

> $omnicaliber-coverage Rank the sources our checks miss.
> Use existing reports and leave the project unchanged.

If a skill is missing, check for `SKILL.md` directly in its directory.
For example, look for `.agents/skills/omnicaliber-policy-audit/SKILL.md`.

## Manage project skills

Check for updates and local changes before you update a skill.

```sh
npx skills check --project
```

To update only the audit skill, run this command.

```sh
npx skills update omnicaliber-policy-audit --project
```

Commit `skills-lock.json` to record the selected versions.
In a new checkout, restore the skills from that file.

```sh
npx skills install --agent codex
```

To remove the audit skill from the project, run this command.

```sh
npx skills remove omnicaliber-policy-audit
```

Check the list again with `npx skills list`.
