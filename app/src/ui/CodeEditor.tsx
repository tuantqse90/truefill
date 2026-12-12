// The code editor: Python with the app's colours, an error line, numbers that can be dragged, and suggestions
// from the library's own description while typing (ui/suggest.ts).
//
// A "number" is a literal in the code that the host found (the default of a `Param`): it is drawn as a yellow pill,
// dragging it sideways (or the arrow keys while it is focused) rewrites the literal, and `onChange` fires as for
// any other edit. The pills follow the text while the person types around them; when the host has read the file
// again, pass the new list.
import { useEffect, useRef } from 'react';
import { closeBrackets, closeBracketsKeymap, completionKeymap } from '@codemirror/autocomplete';
import { defaultKeymap, history, historyKeymap, indentWithTab } from '@codemirror/commands';
import { python } from '@codemirror/lang-python';
import { bracketMatching, HighlightStyle, indentOnInput, indentUnit, syntaxHighlighting } from '@codemirror/language';
import { highlightSelectionMatches, searchKeymap } from '@codemirror/search';
import { Compartment, EditorState, RangeSet, StateEffect, StateField } from '@codemirror/state';
import { Decoration, DecorationSet, drawSelection, EditorView, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers, WidgetType } from '@codemirror/view';
import { tags as t } from '@lezer/highlight';
import { Library } from './library';
import { suggest } from './suggest';

/** A literal the person can drag. `line` counts from 1; `col` and `end` are columns in that line (end not included). */
export type Num = { name: string; line: number; col: number; end: number; value: number; lo?: number | null; hi?: number | null; step?: number | null; percent?: boolean; whole?: boolean };
export type Problem = { line: number | null; message?: string };

type Props = {
  value: string;
  onChange?: (code: string) => void;
  nums?: Num[];
  /** Called while a number is dragged, with the value it shows now. */
  onNum?: (name: string, value: number) => void;
  problem?: Problem | null;
  readOnly?: boolean;
  /** ⌘S / Ctrl S. */
  onSave?: () => void;
  label?: string;
  /** F1 on a word: the Docs for it. */
  onHelp?: (word: string) => void;
  /** What the library offers (`useLibrary()`): with it the editor suggests names, values and members as the person types. */
  library?: Library | null;
};

const style = HighlightStyle.define([
  { tag: [t.keyword, t.operatorKeyword, t.controlKeyword, t.definitionKeyword, t.moduleKeyword, t.self, t.bool, t.null], color: 'var(--syn-k)' },
  { tag: [t.string, t.special(t.string)], color: 'var(--syn-s)' },
  { tag: [t.number], color: 'var(--syn-n)' },
  { tag: [t.comment, t.lineComment, t.docString], color: 'var(--low)' },
  { tag: [t.function(t.variableName), t.function(t.propertyName), t.definition(t.function(t.variableName)), t.className, t.definition(t.className)], color: 'var(--syn-f)' },
]);

const look = EditorView.theme({
  '&': { height: '100%', background: 'var(--well)', color: 'var(--ink)', fontSize: '13px' },
  '&.cm-focused': { outline: 'none' },
  '.cm-scroller': { fontFamily: 'var(--mono)', lineHeight: '21px', overflow: 'auto' },
  '.cm-content': { padding: '8px 0', caretColor: 'var(--ink)' },
  '.cm-line': { padding: '0 16px 0 8px' },
  '.cm-gutters': { background: 'var(--well)', color: 'var(--low)', border: 0 },
  '.cm-lineNumbers .cm-gutterElement': { padding: '0 12px 0 0', minWidth: '44px', textAlign: 'right', boxSizing: 'border-box' },
  '.cm-activeLine': { background: 'transparent' },
  '.cm-activeLineGutter': { background: 'transparent', color: 'var(--ink)' },
  '.cm-cursor': { borderLeftColor: 'var(--ink)' },
  '&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection': { background: 'var(--sel)' },
  '.cm-selectionMatch': { background: 'var(--rai)' },
  '.cm-matchingBracket': { background: 'var(--rai)', outline: '1px solid var(--ln)' },
  '.cm-tf-bad': { background: 'color-mix(in srgb, var(--dn) 18%, transparent)' },
  '.cm-tf-badmark': { color: 'var(--dn)', fontWeight: '700' },
  '.cm-tf-badnote': { margin: '0 28px 6px 0', padding: '11px 16px', borderRadius: '0 0 10px 10px', background: 'var(--dn)', color: '#060708', font: '650 13px/1.35 var(--font)', whiteSpace: 'normal' },
  '.cm-tf-num': { display: 'inline-block', height: '19px', lineHeight: '19px', padding: '0 6px', margin: '0 1px', border: 0, borderRadius: '5px', background: 'var(--yel)', color: '#060708',
    font: '700 13px/19px var(--mono)', cursor: 'ew-resize', touchAction: 'none', verticalAlign: 'baseline' },
  '.cm-tooltip': { background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: '8px', color: 'var(--ink)', overflow: 'hidden' },
  // the card of the lit suggestion sits beside the list, outside its box
  '.cm-tooltip.cm-tooltip-autocomplete': { overflow: 'visible' },
  '.cm-tooltip.cm-tooltip-autocomplete > ul': { fontFamily: 'var(--mono)', fontSize: '12.5px', maxHeight: '262px', minWidth: '300px', borderRadius: '8px' },
  '.cm-tooltip-autocomplete ul li': { padding: '3px 10px' },
  '.cm-tooltip-autocomplete ul li[aria-selected]': { background: 'var(--sel)', color: 'var(--ink)' },
  '.cm-tooltip-autocomplete ul completion-section': { font: '600 11px/1 var(--font)', color: 'var(--low)', padding: '8px 10px 4px', border: 0, opacity: 1 },
  '.cm-completionMatchedText': { textDecoration: 'none', fontWeight: '700' },
  '.cm-completionDetail': { color: 'var(--low)', fontStyle: 'normal', marginLeft: '10px' },
  '.cm-tooltip.cm-completionInfo': { padding: 0, width: '340px', maxWidth: '340px' },
  '.cm-tf-doc': { padding: '10px 12px', font: '500 12.5px/1.45 var(--font)', color: 'var(--ink)', maxWidth: '380px', whiteSpace: 'normal' },
  '.cm-tf-sig': { font: '600 12.5px/1.45 var(--mono)', overflowWrap: 'anywhere' },
  '.cm-tf-kind': { color: 'var(--low)', fontSize: '11.5px', marginTop: '2px' },
  '.cm-tf-text': { marginTop: '6px', color: 'var(--mid)' },
  '.cm-tf-low': { color: 'var(--low)' },
  '.cm-tf-code': { fontFamily: 'var(--mono)', fontSize: '12px', color: 'var(--ink)' },
  '.cm-tf-prm': { display: 'grid', gridTemplateColumns: 'auto auto minmax(0,1fr)', gap: '2px 14px', marginTop: '8px', fontSize: '12px', color: 'var(--ink)' },
  '.cm-tf-warn': { marginTop: '8px', color: 'var(--dn)', fontWeight: '600' },
  '.cm-tf-call .cm-tf-sig': { color: 'var(--low)' },
  '.cm-tf-call .cm-tf-now': { color: 'var(--ink)', fontWeight: '700' },
  '.cm-panels': { background: 'var(--pan)', color: 'var(--ink)', borderTop: '1px solid var(--ln)' },
  '.cm-textfield': { background: 'var(--rai)', border: '1px solid var(--ln)', borderRadius: '6px', color: 'var(--ink)' },
  '.cm-button': { background: 'var(--rai)', border: '1px solid var(--ln)', borderRadius: '6px', color: 'var(--ink)', backgroundImage: 'none' },
});

/** How a value is written in the code. */
export function writeNum(n: Pick<Num, 'percent' | 'whole'>, v: number): string {
  if (n.percent) return '"' + String(+(v * 100).toFixed(2)) + '%"';
  if (n.whole) return String(Math.round(v));
  return String(+v.toFixed(6));
}

function range(n: Num): { lo: number; hi: number; step: number } {
  const v = n.value, lo = n.lo ?? (v > 0 ? (n.whole ? Math.max(1, Math.floor(v / 4)) : v / 4) : v < 0 ? v * 4 : -1), hi = n.hi ?? (v > 0 ? v * 4 : v < 0 ? v / 4 : 1);
  let step = n.step ?? 0;
  if (!(step > 0)) { if (n.whole) step = Math.max(1, Math.round((hi - lo) / 200)); else { const raw = (hi - lo) / 200, p = Math.pow(10, Math.floor(Math.log10(raw))); step = [1, 2, 5, 10].map((m) => m * p).find((s) => s >= raw) || raw; } }
  return { lo, hi, step };
}

class Pill extends WidgetType {
  constructor(readonly num: Num, readonly text: string, readonly off: boolean) { super(); }
  eq(o: Pill) { return o.text === this.text && o.num.name === this.num.name && o.off === this.off; }
  toDOM(view: EditorView) {
    const b = document.createElement('button'), n = this.num, { lo, hi, step } = range(n);
    b.type = 'button'; b.className = 'cm-tf-num'; b.textContent = this.text; b.dataset.name = n.name; b.setAttribute('aria-label', `${n.name}, drag or use the arrow keys`);
    if (this.off) { b.style.cursor = 'default'; return b; }
    // a drag is written as typing (`input.type.drag`): the editor's history joins typing that touches the same place
    // into one step, so one undo takes a whole drag back
    let now = n.value, drag: [number, number] | null = null;
    const put = (v: number) => {
      const next = +(Math.round(Math.min(hi, Math.max(lo, v)) / step) * step).toFixed(8);
      if (next === now) return;
      now = next;
      const at = find(view, n.name);
      if (!at) return;
      view.dispatch({ changes: { from: at.from, to: at.to, insert: writeNum(n, next) }, effects: moved.of({ name: n.name, value: next }), userEvent: 'input.type.drag' });
    };
    b.addEventListener('pointerdown', (e) => { drag = [e.clientX, now]; try { b.setPointerCapture(e.pointerId); } catch { /* not a real pointer */ } e.preventDefault(); b.focus(); });
    b.addEventListener('pointermove', (e) => { if (drag) put(drag[1] + (e.clientX - drag[0]) * ((hi - lo) / 420)); });
    const end = () => { drag = null; };
    b.addEventListener('pointerup', end); b.addEventListener('pointercancel', end);
    b.addEventListener('keydown', (e) => { const s = ({ ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 } as Record<string, number>)[e.key]; if (s) { e.preventDefault(); e.stopPropagation(); put(now + s * step); } });
    return b;
  }
  // the widget keeps its own pointer and key events
  ignoreEvent() { return true; }
  // dragging rewrites the text under the pill: keep the same button so the drag goes on
  updateDOM(dom: HTMLElement) { dom.textContent = this.text; return true; }
}

type Held = { num: Num; from: number; to: number };
const setNums = StateEffect.define<{ nums: Num[]; off: boolean }>();
const moved = StateEffect.define<{ name: string; value: number }>();
const setBad = StateEffect.define<{ line: number; message?: string } | null>();

/** Where each number is now. It follows the text as it changes; a number whose text was typed over is dropped. */
const held = StateField.define<{ list: Held[]; off: boolean }>({
  create: () => ({ list: [], off: false }),
  update(v, tr) {
    let { list, off } = v;
    if (tr.docChanged) list = list.map((h) => ({ ...h, from: tr.changes.mapPos(h.from, 1), to: tr.changes.mapPos(h.to, -1) })).filter((h) => h.to > h.from);
    for (const e of tr.effects) {
      if (e.is(moved)) list = list.map((h) => (h.num.name === e.value.name ? { ...h, num: { ...h.num, value: e.value.value } } : h));
      if (e.is(setNums)) {
        off = e.value.off; list = [];
        for (const n of e.value.nums) {
          if (n.line < 1 || n.line > tr.state.doc.lines) continue;
          const l = tr.state.doc.line(n.line), from = l.from + n.col, to = l.from + n.end;
          if (to <= l.to && to > from) list.push({ num: n, from, to });
        }
      }
    }
    return list === v.list && off === v.off ? v : { list, off };
  },
  provide: (f) => [
    EditorView.decorations.from(f, (v): DecorationSet => RangeSet.of(v.list.slice().sort((a, b) => a.from - b.from).map((h) => Decoration.replace({ widget: new Pill(h.num, writeNum(h.num, h.num.value), v.off) }).range(h.from, h.to)), true)),
    EditorView.atomicRanges.from(f, (v) => () => RangeSet.of(v.list.slice().sort((a, b) => a.from - b.from).map((h) => Decoration.mark({}).range(h.from, h.to)), true)),
  ],
});
const find = (view: EditorView, name: string) => view.state.field(held).list.find((h) => h.num.name === name) || null;

const bad = StateField.define<{ line: number; message?: string } | null>({
  create: () => null,
  update(v, tr) { for (const e of tr.effects) if (e.is(setBad)) return e.value; return v; },
});
/** What went wrong, said in a block under the line it happened on. */
class BadNote extends WidgetType {
  constructor(readonly text: string) { super(); }
  eq(o: BadNote) { return o.text === this.text; }
  toDOM() { const d = document.createElement('div'); d.className = 'cm-tf-badnote'; d.setAttribute('role', 'alert'); d.textContent = this.text; return d; }
  ignoreEvent() { return true; }
}
// the error line is a line decoration computed from the field (a line may not exist any more after an edit)
const badLine = EditorView.decorations.compute([bad, 'doc'], (state) => {
  const b = state.field(bad);
  if (!b || b.line < 1 || b.line > state.doc.lines) return Decoration.none;
  const ln = state.doc.line(b.line), out = [Decoration.line({ class: 'cm-tf-bad' }).range(ln.from)];
  if (b.message) out.push(Decoration.widget({ widget: new BadNote(b.message), block: true, side: 1 }).range(ln.to));
  return Decoration.set(out, true);
});

export function CodeEditor({ value, onChange, nums, onNum, problem, readOnly, onSave, label, library, onHelp }: Props) {
  const box = useRef<HTMLDivElement>(null), view = useRef<EditorView | null>(null), ro = useRef(new Compartment()), sg = useRef(new Compartment());
  const cb = useRef({ onChange, onNum, onSave, onHelp });
  cb.current = { onChange, onNum, onSave, onHelp };

  useEffect(() => {
    const v = new EditorView({
      parent: box.current!,
      state: EditorState.create({
        doc: value,
        extensions: [
          lineNumbers(), highlightActiveLineGutter(), history(), drawSelection(), indentOnInput(), bracketMatching(), closeBrackets(), sg.current.of(suggest(library ?? null)), highlightActiveLine(), highlightSelectionMatches(),
          indentUnit.of('    '), EditorState.tabSize.of(4), python(), syntaxHighlighting(style), look, held, bad, badLine,
          keymap.of([{ key: 'Mod-s', preventDefault: true, run: () => { cb.current.onSave?.(); return true; } },
            { key: 'F1', preventDefault: true, run: (v) => { const w = v.state.wordAt(v.state.selection.main.head); cb.current.onHelp?.(w ? v.state.sliceDoc(w.from, w.to) : ''); return true; } }, ...closeBracketsKeymap, ...defaultKeymap, ...searchKeymap, ...historyKeymap, ...completionKeymap, indentWithTab]),
          ro.current.of([EditorState.readOnly.of(!!readOnly), EditorView.editable.of(!readOnly)]),
          EditorView.contentAttributes.of({ 'aria-label': label || 'Code', spellcheck: 'false', autocorrect: 'off', autocapitalize: 'off' }),
          EditorView.updateListener.of((u) => {
            if (u.docChanged) cb.current.onChange?.(u.state.doc.toString());
            for (const tr of u.transactions) for (const e of tr.effects) if (e.is(moved)) cb.current.onNum?.(e.value.name, e.value.value);
          }),
        ],
      }),
    });
    view.current = v;
    return () => { v.destroy(); view.current = null; };
    // the editor is made once; later changes come through the effects below
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // text from outside (another file, a revert): replace only when it differs from what the editor holds
  useEffect(() => { const v = view.current; if (v && value !== v.state.doc.toString()) v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: value } }); }, [value]);
  useEffect(() => { view.current?.dispatch({ effects: ro.current.reconfigure([EditorState.readOnly.of(!!readOnly), EditorView.editable.of(!readOnly)]) }); }, [readOnly]);
  // the library's description arrives after the editor is made
  useEffect(() => { view.current?.dispatch({ effects: sg.current.reconfigure(suggest(library ?? null)) }); }, [library]);
  const key = JSON.stringify(nums || []);
  useEffect(() => { view.current?.dispatch({ effects: setNums.of({ nums: nums || [], off: !!readOnly }) }); /* eslint-disable-next-line react-hooks/exhaustive-deps */ }, [key, readOnly]);
  useEffect(() => {
    const v = view.current; if (!v) return;
    const line = problem?.line ?? null;
    v.dispatch({ effects: setBad.of(line ? { line, message: problem?.message } : null) });
    if (line && line >= 1 && line <= v.state.doc.lines) {
      // only when the line is out of sight: a line that breaks while it is being typed must not move under the hand
      const at = v.state.doc.line(line).from, b = v.lineBlockAt(at), r = v.scrollDOM.getBoundingClientRect(), top = v.documentTop + b.top;
      if (top < r.top || top + b.height > r.bottom) v.dispatch({ effects: EditorView.scrollIntoView(at, { y: 'center' }) });
    }
  }, [problem?.line, problem?.message]);

  return <div ref={box} className="sel" style={{ flex: 1, minHeight: 0, minWidth: 0, height: '100%', overflow: 'hidden', background: 'var(--well)' }} />;
}
