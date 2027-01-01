---
documentation-type: tutorial
title: Keep documentation and code in sync
description: Catch a change to a Python event list when the documentation still shows the old list.
---

Your application sends two types of events. You will add a third event
and see what happens if you forget to update `README.md`.

You need [OmniCaliber CLI](/how-to/install/) 0.12.0 or later
and Git with a user name and email address for local commits.
Start in an empty directory. You need no Python interpreter or API key.

## Check the example

1. Run `git init` in the empty directory.

2. Save this configuration in `omnicaliber.json`.

   ```json
   {
     "rules": {
       "omnicaliber/sync": { "enabled": true }
     }
   }
   ```

3. Save this list in `events.py`. The first comment links the list to part of `README.md`.

   ```python
   # omnicaliber-sync-begin: /README.md#events
   EVENTS = ["created", "deleted"]
   # omnicaliber-sync-end
   ```

4. Save this text in `README.md`. The comments mark the part that describes the events.

   ```markdown
   # Events

   <!-- omnicaliber-label: events -->
   - `created`
   - `deleted`
   <!-- omnicaliber-label-end -->
   ```

5. Check that the link has a target. Save both lists in the first commit.

   ```sh
   omnicaliber check events.py
   git add events.py README.md omnicaliber.json
   git commit -m "Document the first two events"
   ```

## Add an event

1. Change only the line between the comments in `events.py`.

   ```python
   EVENTS = ["created", "deleted", "archived"]
   ```

2. Compare your files with the commit.
   Without `--base`, the rule only checks that the link has a target.

   ```sh
   omnicaliber check --base HEAD events.py
   ```

The CLI reports an error. The Python list changed, but the section
with the label `events` in `README.md` stayed the same.

## Check the result

1. Add `archived` as the third list item between the comments in `README.md`.
2. Run `omnicaliber check --base HEAD events.py` again.

The check passes because both lists changed.
You still need to compare the event names yourself.

For settings in two files, you can also
[compare the values directly](/how-to/sync-values/).
