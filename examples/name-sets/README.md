# Compare names in documentation and code

Run this from the repository root with a build from source.

```sh
omnicaliber check --config examples/name-sets/omnicaliber.json examples/name-sets
```

The command reports four differences. Try each comparison separately
in the playground or edit these files and run the command again.

## Supported rules

- `ads-hide`
- `cookie-banner`
- `popup-block`

## Check one file at a time

Run these commands from the repository root.

```sh
omnicaliber check --config examples/name-sets/omnicaliber.json examples/name-sets/reference.md
omnicaliber check --config examples/name-sets/omnicaliber.json examples/name-sets/quick.md
```

The first check exits 0. The second exits 1 because only `quick.md` contains
`--quiet`. Each check reads both files but reports names only where they occur
in the checked file. Check both paths in CI, even if only one changed.

## Try the fixes

1. Replace `popup-block` above with `tracking-pixel` to match the TypeScript
   registry. Names in this section are outside the selected list.
2. Add `--quiet` to the reference. The quickstart may include `--demo`
   as an explicit exception, and the reference may list extra options.
3. Add `tracking-pixel` to the Python dictionary. Order doesn't matter.
