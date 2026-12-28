---
documentation-type: how-to
title: Check prose and images with Pangram
description: Estimate the cost of a check and review passages or images that Pangram flags.
---

Use CLI 0.13.0 or later.

Use this procedure to check for signs of artificial intelligence (AI) in a document or image.
A high score can help you select passages for review.
It cannot tell you who wrote them.

## Estimate the cost

Open the repository directory. Run the example with the command-line interface (CLI).

```sh
omnicaliber check --config examples/docs/pangram/policy.json \
  --budget examples/docs/pangram/budget.json --plan examples/docs/pangram/article.md
```

The plan needs no key. It sends no content to Pangram.
Look for one entry for `pangram-4.1` and an estimate of $0.05 in `estimated_usd`.
The example budget allows $0.30 per run.
Compare the prices in `budget.json` with [Pangram rates](https://www.pangram.com/pricing).

## Select the threshold

The example uses this policy in `examples/docs/pangram/policy.json`.

<!-- example: examples/docs/pangram/policy.json -->

```json
{
  "decisions": {
    "provider": "pangram",
    "concurrency": 1
  },
  "rules": {
    "omnicaliber/ai-generated-prose": {
      "severity": "error",
      "confidence_threshold": 0.95,
      "options": {
        "min_characters": 300,
        "include_ai_assisted": false
      }
    },
    "omnicaliber/ai-generated-image": {
      "severity": "error",
      "confidence_threshold": 0.95
    }
  }
}
```

The prose rule checks the text that OmniCaliber extracts from the document.
It skips documents with fewer than 300 characters after it excludes spaces and other whitespace.
Change `min_characters` to adjust this limit.

Pangram scores each passage. The rule uses the probability of AI generation.
Set `include_ai_assisted` to `true` to include the probability of AI editing.
The threshold applies to each passage. It does not specify a percentage of the document.

## Run the check

Set `PANGRAM_API_KEY` in your environment or in a local `.env` file.
Keep this key out of the policy and version control.
If you use a local `.env` file, add `.env` to `.gitignore`.
See [Keep the cache out of Git](/how-to/check-local-files/#keep-the-cache-out-of-git).
A live check sends the extracted prose to Pangram and can use credits.

```sh
omnicaliber check --config examples/docs/pangram/policy.json \
  --budget examples/docs/pangram/budget.json --accounting-report costs.json \
  examples/docs/pangram/article.md
```

To check a saved HTML page, replace the article path with the file path.
The check excludes scripts. It does not download linked images.

Select the image rule to send the original Portable Network Graphics (PNG) file.
Replace `figure.png` with your file path.

```sh
omnicaliber check --config examples/docs/pangram/policy.json \
  --budget examples/docs/pangram/budget.json \
  --rule omnicaliber/ai-generated-image figure.png
```

## Read the report

With this policy, a score of 0.95 or higher causes an error.
Use `--show-low-confidence` to see lower scores.
If the budget blocks a request, the check is incomplete.
Read `budget_skipped` and `accounted_usd` in the report.

## Verify reuse after a markup change

Run the article check once. Add two blank lines before the first paragraph.
Run the same command again before the cache entry expires.
Look for a hit in `cache_savings.hits` and no new charge in `accounted_usd`.
If Pangram flagged a passage, its location moves with the text.

The cache compares extracted prose or the original image bytes.
You can change the threshold without another request.
A change to the prose, an expired entry or `--no-cache` can cause another charge.
The plan always estimates a fresh check.

### Compare extraction and request costs

Run the example from the repository root with Bash, Python 3 and the CLI on your search path.
Set `PANGRAM_API_KEY` first. The example sends two versions of the sample article to Pangram.
It limits each new request to an estimated $0.05.
The other checks have a zero budget.

```sh
bash examples/docs/pangram/reuse.sh
```

1. The initial check builds a view and sends one request for an estimated $0.05.
2. The same file uses both caches. The cost is zero.
3. New markup requires a new view. The cached decision keeps the cost at zero.
4. New prose requires a new view and one request for an estimated $0.05.

Read the view counts on standard error.
The script prints the request count and estimated savings from each accounting report.
Check the location of the first finding after the markup change.
The example removes its temporary cache when it exits.

The CLI saves complete views by default. Use `--verbose` to see the view counts.
The accounting report includes these counts under `view_cache`.
The CLI stores views in `.omnicaliber-cache/views` by default.
The CLI checks the storage format automatically.

After a font or language data update, delete `views` from the cache directory.
This keeps the saved decisions.
Change `--cache-namespace` to invalidate both views and decisions.
The shorter of the original and current `--cache-ttl-seconds` limits reuse.
Use `--no-cache` to bypass both caches.

The CLI can store Markdown, MDX and HTML prose, embedded images, rendered pages and optical character recognition (OCR) results.
It checks source bytes, field selections, extraction settings and program files.
It skips incomplete views and entries above 8 MiB.

<!-- TODO(release:0.20.0): Verify that the CLI caches component OCR results and audio transcripts. -->

**Unreleased.** Check the [release notes](https://github.com/omnicaliber/omnicaliber/releases) for your tag.
If your release lacks this default, [build the CLI from `main`](/how-to/build-cli/).

By default, the CLI also keeps validated results from approved OCR components and complete audio transcripts on disk.
Before reuse, the CLI checks the results against the current image or recording.

A transcription command can switch models without a change to the program file.
If you use `cache_key: "provider"`, include the active model revision in the provider key.
Without a provider key, change `--cache-namespace` before you use a different model.

Use the same access and retention rules for cached views as for the source files.
For example, give access to a transcript only to people who can read the recording.
Use `--cache-dir` to separate sources with different access requirements.
Allow only trusted users to write to the cache.
Expiration alone does not remove files.

## Use a different detector

OmniCaliber has no built-in GPTZero provider.
For a custom integration, [write a Python rule](/how-to/python-rule/) that requires `prose`.
Use the following procedure in the worker.

1. Read `document.prose`. Apply the minimum length before the request.
2. Send the text in the `document` field of a [GPTZero request](https://gptzero.me/machine-learning).
   Use `POST https://api.gptzero.me/v2/predict/text` and the `x-api-key` header.
3. Read the [document classification](https://support.gptzero.me/articles/7409387316-what-do-ai-subclass-categories-mean).
   Keep `mixed` separate from `ai`. Select a threshold with samples of known origin.
4. Use `document.file_finding` for a document score that meets your threshold.
   Report a worker error if the request fails or the score is missing.

Direct worker requests bypass the CLI budget.
Enforce a spending limit before each request or add a native provider that uses the shared account.
