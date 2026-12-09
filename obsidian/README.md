# Obsidian plugin

Run **OmniCaliber: Check current note** from Obsidian's command palette.
The plugin checks unsaved Markdown text for em dashes, repeated sentences, and
placeholder prose. Findings appear as underlines in the editor. Hover or click
an underline to see its message, severity, and rule. You can assign commands
hotkeys in Obsidian settings.

Use **Next finding** and **Previous finding** to select findings and show their
details without a mouse. Navigation wraps around the note. Escape closes the
popup. **Show findings** opens a sidebar with source context and buttons that
select each finding. The ribbon button and desktop status item also open this
sidebar. It stays open while you edit; checks never open it automatically.
**Clear findings** removes the markings without changing your note.

Checks run locally using the project's browser/Wasm binding. The bundle includes
the engine; it needs no server, API key, native addon, or network connection.
The TypeScript SDK currently loads a platform-specific Node addon, so this plugin
uses the browser binding directly from TypeScript.

## Build and install

Prerequisites: Node 24.12 or newer, Rust, the `wasm32-unknown-unknown` target,
and `wasm-bindgen-cli` matching Cargo.lock, currently 0.2.105.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.105 --locked
just obsidian-check
```

Copy `main.js`, `manifest.json`, and `styles.css` from `obsidian/dist/` into
`<vault>/.obsidian/plugins/omnicaliber/`. If your vault uses a custom
configuration directory, replace `.obsidian` with that directory. Reload
Obsidian and enable **OmniCaliber** under **Settings > Community plugins**.
This is a manual installation; the plugin has not been submitted to the
community directory.

The bundle uses browser APIs and declares mobile support. Automated tests run
the production bundle and a real CodeMirror editor in Chromium with a simulated
Obsidian API; desktop and mobile app testing is still needed before release.

## Scope

This first version checks one whole note on demand, up to 256 KiB of UTF-8 text.
It never edits the note. Changed text or a switched note clears obsolete
findings immediately; run the command again for fresh findings. Errors and
incomplete checks appear in the status item and sidebar.

Parsing follows the browser binding's CommonMark behavior. Obsidian properties,
wikilinks, and embeds have no special handling. There are no automatic checks,
vault-wide scans, settings, persistent ignores, fixes, or remote model calls.

[LanguageTool's plugin](https://github.com/wrenger/obsidian-languagetool#setting-up--use-case)
provides whole-note and selection commands, inline suggestions, and automatic
checking. Its on-demand check informed this smaller first version.
The build follows Obsidian's
[sample plugin](https://github.com/obsidianmd/obsidian-sample-plugin), emitting a
CommonJS `main.js` with the host's `obsidian` module external.

The UI survey compares Harper, LanguageTool,
Linter, and Vale and records the rationale for inline findings and a sidebar.
