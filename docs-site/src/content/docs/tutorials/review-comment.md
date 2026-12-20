---
documentation-type: tutorial
title: Turn a review comment into a lint rule
description: Use the OmniCaliber skills to check billing terms without changing support guides.
---

A reviewer keeps asking for the same correction.
"Use invoice in billing guides. Keep ticket in support guides."
You will give this comment to a coding agent and test where the rule applies.

You need Git, Node.js with `npx`, the [OmniCaliber CLI](/how-to/install/)
and the Codex CLI. Use only the sample files.
Your agent can send files to its provider. Charges can apply.

## Check the example

1. Start in a new directory and make two guides with identical text.

   ```sh
   git init
   mkdir billing support
   echo 'Open the ticket.' > billing/start.md
   echo 'Open the ticket.' > support/start.md
   omnicaliber check billing/start.md support/start.md
   ```

   The default rules accept "ticket" in both files.

2. [Install the OmniCaliber skills](/how-to/agent-skills/) in this directory.

3. Start a new Codex session and enter this request.

   ```text
   $omnicaliber-policy Our documentation team requires "invoice" in
   billing guides where authors keep writing "ticket". Support guides
   must permit "ticket". Configure omnicaliber/preferred-terms for
   billing Markdown only. Keep the sample files unchanged. Use local
   checks only. Show me the configuration and the test results.
   ```

4. Examine the change to the project configuration.
   Compare the result with this example of `omnicaliber.json`.
   The file pattern limits the rule to the billing directory.

   ```json
   {
     "rules": {},
     "overrides": [
       {
         "files": ["billing/*.md"],
         "rules": {
           "omnicaliber/preferred-terms": {
             "enabled": true,
             "severity": "error",
             "options": {
               "terms": { "ticket": "invoice" },
               "whole_words": true,
               "case_sensitive": false
             }
           }
         }
       }
     ]
   }
   ```

## Test the boundary

1. Run the same command in your terminal.

   ```sh
   omnicaliber check billing/start.md support/start.md
   ```

   Expect one `omnicaliber/preferred-terms` finding in `billing/start.md`.
   A finding in `support/start.md` means the rule applies too widely.

2. Ask the agent to check the configuration.

   ```text
   $omnicaliber-policy-audit Show which rules apply to each guide.
   Explain any difference from the review comment. Do not edit files.
   ```

3. If the result differs from the comment, ask the agent to correct the file pattern.
   Repeat the check before you continue.

## Check the result

1. Save the examples as a regression test with this request.

   ```text
   $omnicaliber-regression Test that "Open the ticket." gives a finding
   only in billing and that "Open the invoice." passes in billing.
   Keep the two guides unchanged. Run the tests and show the command.
   ```

2. Correct the billing guide and check both files.

   ```sh
   echo 'Open the invoice.' > billing/start.md
   omnicaliber check billing/start.md support/start.md
   ```

Neither guide gives a terminology finding. The support guide still says "ticket".

In a project with Git history, ask `$omnicaliber-history` to find repeated
corrections. Review the examples before you select another rule.
