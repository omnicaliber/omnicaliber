import { StateEffect, StateField } from '@codemirror/state';
import {
  Decoration,
  EditorView,
  hoverTooltip,
  showTooltip,
  type Tooltip,
  ViewPlugin,
  type ViewUpdate,
} from '@codemirror/view';
import { editorInfoField } from 'obsidian';
import type { Finding } from './engine';

export interface Snapshot {
  path: string;
  findings: Finding[];
  status: string;
}
export const setSnapshot = StateEffect.define<Snapshot>();
export const selectFinding = StateEffect.define<Finding | undefined>();

export const snapshotField = StateField.define<Snapshot | undefined>({
  create: () => undefined,
  update(snapshot, transaction) {
    const path = transaction.state.field(editorInfoField, false)?.file?.path;
    if (transaction.docChanged || (snapshot && snapshot.path !== path)) {
      snapshot = {
        path: path ?? '',
        findings: [],
        status: 'Note changed. Check again.',
      };
    }
    for (const effect of transaction.effects) {
      if (effect.is(setSnapshot)) {
        snapshot = effect.value;
      }
    }
    return snapshot;
  },
  provide: (field) =>
    EditorView.decorations.from(field, (snapshot) =>
      Decoration.set(
        (snapshot?.findings ?? [])
          .filter((finding) => finding.utf16.end > finding.utf16.start)
          .map((finding) =>
            Decoration.mark({
              class: `omnicaliber-mark omnicaliber-${finding.severity}`,
              attributes: {
                'aria-label': `${finding.severity}: ${finding.message}`,
              },
            }).range(finding.utf16.start, finding.utf16.end),
          ),
        true,
      ),
    ),
});

function tooltip(finding: Finding): Tooltip {
  return {
    pos: finding.utf16.start,
    end: finding.utf16.end,
    above: true,
    create(view) {
      const dom = view.dom.ownerDocument.createElement('div');
      dom.className = 'omnicaliber-tooltip';
      dom.setAttribute('role', 'status');
      const message = dom.appendChild(
        view.dom.ownerDocument.createElement('p'),
      );
      message.textContent = finding.message;
      const details = dom.appendChild(
        view.dom.ownerDocument.createElement('small'),
      );
      details.textContent = `${finding.severity} · ${finding.rule_id} · Line ${finding.line}`;
      return { dom };
    },
  };
}

const selectedField = StateField.define<Finding | undefined>({
  create: () => undefined,
  update(finding, transaction) {
    if (
      transaction.docChanged ||
      transaction.selection ||
      transaction.effects.some((effect) => effect.is(setSnapshot))
    ) {
      finding = undefined;
    }
    for (const effect of transaction.effects) {
      if (effect.is(selectFinding)) {
        finding = effect.value;
      }
    }
    return finding;
  },
  provide: (field) =>
    showTooltip.compute([field, snapshotField], (state) => {
      const finding = state.field(field);
      return finding && state.field(snapshotField)?.findings.includes(finding)
        ? tooltip(finding)
        : null;
    }),
});

export function goToFinding(view: EditorView, finding: Finding) {
  if (!view.state.field(snapshotField)?.findings.includes(finding)) {
    return;
  }
  view.dispatch({
    selection: { anchor: finding.utf16.start, head: finding.utf16.end },
    effects: [
      selectFinding.of(finding),
      EditorView.scrollIntoView(finding.utf16.start, { y: 'center' }),
    ],
  });
  view.focus();
}

export function moveFinding(view: EditorView, direction: 'next' | 'previous') {
  const findings = view.state.field(snapshotField)?.findings ?? [];
  if (findings.length === 0) {
    return;
  }
  const selected = view.state.field(selectedField);
  const index = selected ? findings.indexOf(selected) : -1;
  let finding: Finding;
  if (index >= 0) {
    const step = direction === 'next' ? 1 : -1;
    finding = findings[(index + step + findings.length) % findings.length];
  } else {
    const cursor = view.state.selection.main.from;
    finding =
      direction === 'next'
        ? (findings.find((item) => item.utf16.end > cursor) ?? findings[0])
        : ([...findings].reverse().find((item) => item.utf16.start <= cursor) ??
          findings[findings.length - 1]);
  }
  goToFinding(view, finding);
}

export function editorExtension(views: Set<EditorView>, changed: () => void) {
  return [
    snapshotField,
    selectedField,
    ViewPlugin.fromClass(
      class {
        constructor(readonly view: EditorView) {
          views.add(view);
        }
        update(update: ViewUpdate) {
          if (
            update.startState.field(snapshotField) !==
            update.state.field(snapshotField)
          ) {
            changed();
          }
        }
        destroy() {
          views.delete(this.view);
          changed();
        }
      },
    ),
    hoverTooltip(
      (view, position) => {
        if (view.state.field(selectedField)) {
          return null;
        }
        const finding = view.state
          .field(snapshotField)
          ?.findings.find(
            (item) => position >= item.utf16.start && position < item.utf16.end,
          );
        return finding ? tooltip(finding) : null;
      },
      {
        hideOn: (tr) =>
          tr.startState.field(snapshotField) !==
            tr.state.field(snapshotField) ||
          tr.docChanged ||
          tr.effects.some(
            (effect) => effect.is(selectFinding) || effect.is(setSnapshot),
          ),
      },
    ),
    EditorView.domEventHandlers({
      click(event, view) {
        const position = view.posAtCoords({
          x: event.clientX,
          y: event.clientY,
        });
        if (position === null) {
          return false;
        }
        const finding = view.state
          .field(snapshotField)
          ?.findings.find(
            (item) => position >= item.utf16.start && position < item.utf16.end,
          );
        view.dispatch({ effects: selectFinding.of(finding) });
        return false;
      },
      keydown(event, view) {
        if (event.key !== 'Escape' || !view.state.field(selectedField)) {
          return false;
        }
        view.dispatch({ effects: selectFinding.of(undefined) });
        return true;
      },
    }),
  ];
}
