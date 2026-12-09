import * as state from '@codemirror/state';
import * as view from '@codemirror/view';

HTMLElement.prototype.empty = function () {
  this.replaceChildren();
};
HTMLElement.prototype.addClass = function (name) {
  this.classList.add(name);
};
HTMLElement.prototype.setText = function (text) {
  this.textContent = text;
};
HTMLElement.prototype.createEl = function (tag, options = {}) {
  const element = document.createElement(tag);
  if (options.text) {
    element.textContent = options.text;
  }
  if (options.cls) {
    element.className = options.cls;
  }
  this.append(element);
  return element;
};

const changeFile = state.StateEffect.define();
const editorInfoField = state.StateField.define({
  create: () => null,
  update(value, transaction) {
    for (const effect of transaction.effects) {
      if (effect.is(changeFile)) {
        value = effect.value;
      }
    }
    return value;
  },
});
class ItemView {
  constructor(leaf) {
    this.leaf = leaf;
    this.contentEl = document.querySelector('#sidebar');
  }
}
class MarkdownView {}
class Notice {
  constructor(message) {
    window.host.notices.push(message);
  }
}
const workspace = {
  activeEditor: null,
  leaves: [],
  events: new Map(),
  on(name, callback) {
    this.events.set(name, callback);
    return {};
  },
  emit(name) {
    this.events.get(name)?.();
  },
  getLeavesOfType() {
    return this.leaves;
  },
  getRightLeaf() {
    const leaf = {
      async setViewState() {
        this.view = window.host.plugin.factory(this);
        workspace.leaves.push(this);
        await this.view.onOpen();
      },
    };
    return leaf;
  },
  revealLeaf(leaf) {
    this.activeView = leaf.view;
    this.activeEditor = null;
    this.emit('active-leaf-change');
  },
  getActiveViewOfType(type) {
    return this.activeView instanceof type ? this.activeView : null;
  },
  detachLeavesOfType() {
    this.leaves = [];
    document.querySelector('#sidebar').replaceChildren();
  },
};
class Plugin {
  app = { workspace };
  commands = new Map();
  cleanups = [];
  registerEditorExtension(extension) {
    this.extension = extension;
  }
  registerView(_type, factory) {
    this.factory = factory;
  }
  addStatusBarItem() {
    return document.querySelector('#status');
  }
  registerDomEvent(element, type, callback) {
    element.addEventListener(type, callback);
    this.cleanups.push(() => element.removeEventListener(type, callback));
  }
  addRibbonIcon(_icon, _label, callback) {
    this.ribbon = callback;
  }
  addCommand(command) {
    this.commands.set(command.id, command);
  }
  registerEvent() {}
}

window.host = {
  notices: [],
  require(name) {
    if (name === 'obsidian') {
      return { Plugin, ItemView, MarkdownView, Notice, editorInfoField };
    }
    if (name === '@codemirror/state') {
      return state;
    }
    if (name === '@codemirror/view') {
      return view;
    }
    throw new Error(`Unexpected dependency: ${name}`);
  },
  async start(source) {
    this.plugin = new window.module.exports.default();
    await this.plugin.onload();
    this.open(source, 'Note.md');
  },
  open(source, path) {
    if (this.editor) {
      this.editor.destroy();
    }
    const info = { editor: {}, file: { path, extension: 'md' } };
    workspace.activeEditor = info;
    this.editor = new view.EditorView({
      doc: source,
      extensions: [editorInfoField.init(() => info), this.plugin.extension],
      parent: document.querySelector('#editor'),
    });
  },
  run(id = 'check-current-note') {
    const command = this.plugin.commands.get(id);
    return command.checkCallback
      ? command.checkCallback(false)
      : command.callback();
  },
  selection() {
    const range = this.editor.state.selection.main;
    return [range.from, range.to];
  },
  edit(text) {
    this.editor.dispatch({
      changes: { from: 0, to: this.editor.state.doc.length, insert: text },
    });
  },
  switchSameEditor(path) {
    const info = {
      editor: this.editor.state.field(editorInfoField).editor,
      file: { path, extension: 'md' },
    };
    workspace.activeEditor = info;
    this.editor.dispatch({ effects: changeFile.of(info) });
  },
  unload() {
    this.plugin.onunload();
    this.editor.destroy();
    for (const cleanup of this.plugin.cleanups) {
      cleanup();
    }
  },
};
window.require = window.host.require;
window.module = { exports: {} };
