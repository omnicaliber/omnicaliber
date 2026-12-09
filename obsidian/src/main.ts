import type { EditorView } from '@codemirror/view';
import {
  editorInfoField,
  ItemView,
  MarkdownView,
  Notice,
  Plugin,
  type WorkspaceLeaf,
} from 'obsidian';
import {
  editorExtension,
  goToFinding,
  moveFinding,
  type Snapshot,
  setSnapshot,
  snapshotField,
} from './editor';
import { check, initialize } from './engine';

const VIEW_TYPE = 'omnicaliber-findings';

export default class OmniCaliberPlugin extends Plugin {
  private editors = new Set<EditorView>();
  private status?: HTMLElement;
  private lastEditor?: EditorView;
  private refreshQueued = false;
  private unloaded = false;

  async onload() {
    await initialize();
    if (this.unloaded) {
      return;
    }
    this.registerEditorExtension(
      editorExtension(this.editors, () => this.scheduleRefresh()),
    );
    this.registerView(VIEW_TYPE, (leaf) => new FindingsView(leaf, this));
    this.status = this.addStatusBarItem();
    this.status.addClass('mod-clickable');
    this.status.setAttribute('aria-label', 'Show lint findings');
    this.registerDomEvent(this.status, 'click', () => {
      void this.showFindings();
    });
    this.addRibbonIcon('list-checks', 'Show lint findings', () => {
      void this.showFindings();
    });
    this.addCommand({
      id: 'show-findings',
      name: 'Show findings',
      callback: () => this.showFindings(),
    });
    this.addCommand({
      id: 'check-current-note',
      name: 'Check current note',
      checkCallback: (checking) => {
        const editor = this.currentEditor();
        if (!editor) {
          return false;
        }
        if (!checking) {
          this.run(editor);
        }
        return true;
      },
    });
    for (const direction of ['next', 'previous'] as const) {
      this.addCommand({
        id: `${direction}-finding`,
        name: `${direction === 'next' ? 'Next' : 'Previous'} finding`,
        checkCallback: (checking) => {
          const view = this.currentEditor();
          const findings = view?.state.field(snapshotField)?.findings ?? [];
          if (!view || findings.length === 0) {
            return false;
          }
          if (!checking) {
            moveFinding(view, direction);
          }
          return true;
        },
      });
    }
    this.addCommand({
      id: 'clear-findings',
      name: 'Clear findings',
      checkCallback: (checking) => {
        const editor = this.currentEditor();
        if (!editor) {
          return false;
        }
        if (!checking) {
          editor.dispatch({
            effects: setSnapshot.of({
              path: this.path(editor),
              findings: [],
              status: 'Findings cleared. Check again.',
            }),
          });
        }
        return true;
      },
    });
    this.registerEvent(
      this.app.workspace.on('active-leaf-change', () => this.scheduleRefresh()),
    );
    this.registerEvent(
      this.app.workspace.on('file-open', () => this.scheduleRefresh()),
    );
    this.scheduleRefresh();
  }

  currentEditor(): EditorView | undefined {
    const active = this.app.workspace.activeEditor;
    if (!active && this.app.workspace.getActiveViewOfType(FindingsView)) {
      return this.lastEditor && this.editors.has(this.lastEditor)
        ? this.lastEditor
        : undefined;
    }
    if (
      !active?.editor ||
      active.file?.extension !== 'md' ||
      (active instanceof MarkdownView && active.getMode() !== 'source')
    ) {
      return undefined;
    }
    this.lastEditor = [...this.editors].find(
      (view) =>
        view.state.field(editorInfoField, false)?.editor === active.editor,
    );
    return this.lastEditor;
  }

  private path(view: EditorView): string {
    return view.state.field(editorInfoField, false)?.file?.path ?? '';
  }

  private run(view: EditorView) {
    try {
      const result = check(view.state.doc.toString());
      const complete =
        result.errors.length === 0 &&
        result.coverage.every((item) => item.status === 'completed');
      const findings = [...result.findings].sort(
        (a, b) => a.utf16.start - b.utf16.start || a.utf16.end - b.utf16.end,
      );
      const status = complete
        ? `${findings.length} ${findings.length === 1 ? 'finding' : 'findings'}`
        : `Check incomplete. ${result.errors.join(' ')}`;
      view.dispatch({
        effects: setSnapshot.of({ path: this.path(view), findings, status }),
      });
      new Notice(`OmniCaliber: ${status}`);
    } catch (error) {
      const status = `Check failed: ${String(error)}`;
      view.dispatch({
        effects: setSnapshot.of({
          path: this.path(view),
          findings: [],
          status,
        }),
      });
      new Notice(status);
    }
  }

  private async showFindings() {
    let leaf: WorkspaceLeaf | undefined =
      this.app.workspace.getLeavesOfType(VIEW_TYPE)[0];
    if (!leaf) {
      leaf = this.app.workspace.getRightLeaf(false) ?? undefined;
      if (!leaf) {
        return;
      }
      await leaf.setViewState({ type: VIEW_TYPE, active: true });
    }
    await this.app.workspace.revealLeaf(leaf);
    this.scheduleRefresh();
  }

  private scheduleRefresh() {
    if (this.refreshQueued || this.unloaded) {
      return;
    }
    this.refreshQueued = true;
    // CodeMirror updates cannot dispatch another editor transaction synchronously.
    queueMicrotask(() => {
      this.refreshQueued = false;
      if (this.unloaded) {
        return;
      }
      const editor = this.currentEditor();
      const snapshot = editor?.state.field(snapshotField);
      this.status?.setText(
        `Lint: ${editor ? (snapshot?.status ?? 'Not checked') : 'No Markdown editor'}`,
      );
      for (const leaf of this.app.workspace.getLeavesOfType(VIEW_TYPE)) {
        if (leaf.view instanceof FindingsView) {
          leaf.view.render(editor);
        }
      }
    });
  }

  onunload() {
    this.unloaded = true;
    this.app.workspace.detachLeavesOfType(VIEW_TYPE);
    this.editors.clear();
  }
}

class FindingsView extends ItemView {
  private rendered = false;
  private renderedEditor?: EditorView;
  private renderedSnapshot?: Snapshot;
  constructor(
    leaf: WorkspaceLeaf,
    private plugin: OmniCaliberPlugin,
  ) {
    super(leaf);
  }
  getViewType() {
    return VIEW_TYPE;
  }
  getDisplayText() {
    return 'Lint findings';
  }
  getIcon() {
    return 'list-checks';
  }
  async onOpen() {
    this.render(this.plugin.currentEditor());
  }

  render(editor?: EditorView) {
    const snapshot = editor?.state.field(snapshotField);
    if (
      this.rendered &&
      editor === this.renderedEditor &&
      snapshot === this.renderedSnapshot
    ) {
      return;
    }
    this.rendered = true;
    this.renderedEditor = editor;
    this.renderedSnapshot = snapshot;
    this.contentEl.empty();
    this.contentEl.addClass('omnicaliber-findings');
    this.contentEl.createEl('h2', { text: 'Lint findings' });
    if (!editor) {
      this.contentEl.createEl('p', {
        text: 'Open a Markdown note in editing mode.',
      });
      return;
    }
    this.contentEl.createEl('p', {
      text: snapshot?.status ?? 'Run Check current note to see findings.',
    });
    if (!snapshot) {
      return;
    }
    this.contentEl.createEl('p', {
      text: snapshot.path,
      cls: 'omnicaliber-path',
    });
    const list = this.contentEl.createEl('ul');
    for (const finding of snapshot.findings) {
      const item = list.createEl('li');
      const button = item.createEl('button', {
        text: `Line ${finding.line}: ${finding.message}`,
      });
      item.createEl('small', {
        text: `${finding.severity} · ${finding.rule_id}`,
      });
      const line = editor.state.doc.lineAt(finding.utf16.start);
      item.createEl('p', {
        text: line.text.slice(0, 240),
        cls: 'omnicaliber-context',
      });
      button.addEventListener('click', () => {
        if (
          this.plugin.currentEditor() !== editor ||
          editor.state.field(snapshotField) !== snapshot
        ) {
          return;
        }
        goToFinding(editor, finding);
      });
    }
  }
}
