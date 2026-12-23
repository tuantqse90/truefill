// Suggestions while typing, from the library's own description (ui/library.ts):
//   - a list of names as letters are typed (every indicator, the rules, Bot and Param), each with a card that says
//     what it takes and gives; picking one writes the call and adds it to the `from truefill import …` line
//   - what follows a dot: `self.`, `bar.`, a series, the lines of an indicator (`bollinger(20, 2).` offers `.low`)
//   - the values of a call while the cursor is inside its brackets, the one being typed in bold
//   - the same card when the pointer rests on a name
// What a name is (a series, lines, the bot) is worked out from the text alone: good enough for bot files, and when
// it can not tell it offers nothing rather than something wrong.
import { autocompletion, Completion, CompletionContext, CompletionResult, CompletionSource, insertBracket, pickedCompletion } from '@codemirror/autocomplete';
import { globalCompletion, localCompletionSource } from '@codemirror/lang-python';
import { syntaxTree } from '@codemirror/language';
import { ChangeSpec, EditorState, Extension, StateField } from '@codemirror/state';
import { EditorView, hoverTooltip, showTooltip, Tooltip } from '@codemirror/view';
import { Entry, Library, Member } from './library';

type T = { t: string; of?: Entry } | null;
type Part = { name: string; suf: ('call' | 'index')[] };
type Ctx = { lib: Library; names: Map<string, Entry>; text: string; pos: number; depth: number };

const OPEN: Record<string, string> = { ')': '(', ']': '[', '}': '{' };

/** The bracket that opens the one closed at `at`, or -1. */
function opener(s: string, at: number): number {
  const stack: string[] = [];
  for (let i = at; i >= 0; i--) {
    const ch = s[i];
    if (ch === ')' || ch === ']' || ch === '}') stack.push(OPEN[ch]);
    else if (ch === '(' || ch === '[' || ch === '{') { if (stack.pop() !== ch) return -1; if (!stack.length) return i; }
  }
  return -1;
}

/** The expression that ends at `end`, as its dotted parts: `self.bb.low`, `bollinger(20, 2).low`. */
function chain(s: string, end: number): { parts: Part[]; from: number } | null {
  const parts: Part[] = [];
  let i = end;
  for (;;) {
    const suf: ('call' | 'index')[] = [];
    while (i > 0 && (s[i - 1] === ')' || s[i - 1] === ']')) {
      const open = opener(s, i - 1);
      if (open < 0) return null;
      suf.unshift(s[i - 1] === ')' ? 'call' : 'index');
      i = open;
    }
    let j = i;
    while (j > 0 && /[A-Za-z0-9_]/.test(s[j - 1])) j--;
    if (j === i || /[0-9]/.test(s[j])) return null;
    parts.unshift({ name: s.slice(j, i), suf });
    i = j;
    if (s[i - 1] === '.') { i--; continue; }
    return { parts, from: i };
  }
}

/** The text with what is inside brackets and quotes blanked, so only the top level is left to look at. */
function top(e: string): string {
  let out = '', depth = 0, q = '';
  for (const ch of e) {
    if (q) { out += ' '; if (ch === q) q = ''; continue; }
    if (ch === '"' || ch === "'") { q = ch; out += ' '; continue; }
    if (ch === ')' || ch === ']' || ch === '}') depth--;
    out += depth > 0 ? ' ' : ch;
    if (ch === '(' || ch === '[' || ch === '{') depth++;
  }
  return out;
}

const gives = (r: string | null | undefined, of?: Entry): T => (r === 'Series' || r === 'Cash' || r === 'Bar' ? { t: r } : r === 'Lines' ? { t: 'Lines', of } : null);
const after = (t: T, suf: string[]): T => (suf.length ? null : t);
const esc = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** The class the cursor is in extends Bot, or Indicator. */
function selfType(c: Ctx): string {
  const all = [...c.text.slice(0, c.pos).matchAll(/^class\s+\w+\s*\(([^)]*)\)/gm)], last = all[all.length - 1];
  return last && /\bIndicator\b/.test(last[1]) ? 'Indicator' : 'Bot';
}

/** What a name was last set to above the cursor (`fast = ema(20)`), as text. */
function assigned(name: string, c: Ctx): string | null {
  const all = [...c.text.slice(0, c.pos).matchAll(new RegExp('^[ \\t]*' + esc(name) + '\\s*=(?!=)\\s*(.+)$', 'gm'))], last = all[all.length - 1];
  return last ? last[1].split(/\s+#/)[0] : null;
}

/** What `self.name` is set to: in the class body (`fast = Param(15, 5, 60)`) or anywhere as `self.name = …`. */
function attr(name: string, c: Ctx): string | null {
  const m = new RegExp('^(?: {4}|\\t)' + esc(name) + '\\s*=(?!=)\\s*(.+)$', 'm').exec(c.text) || new RegExp('self\\.' + esc(name) + '\\s*=(?!=)\\s*(.+)$', 'm').exec(c.text);
  return m ? m[1].split(/\s+#/)[0] : null;
}

/** The name the bar is handed under (`def on_bar(self, bar)`), or the series of an indicator of one's own. */
function handed(name: string, c: Ctx): T {
  const all = [...c.text.slice(0, c.pos).matchAll(/^[ \t]+def\s+(\w+)\s*\(\s*self\s*,\s*(\w+)/gm)], last = all[all.length - 1];
  if (!last || last[2] !== name) return null;
  return last[1] === 'on_bar' ? { t: 'Bar' } : last[1] === 'compute' || last[1] === 'mark' ? { t: 'Series' } : null;
}

function typeOf(expr: string, c: Ctx): T {
  if (c.depth > 5) return null;
  const d = { ...c, depth: c.depth + 1 };
  let e = expr.trim();
  const t = top(e);
  if (/[<>]|[=!]=|\b(and|or|not|if|else|for|in|is)\b/.test(t)) return null;
  // maths on a series is a series: split on the operators of the top level
  const cuts: number[] = [];
  for (let i = 1; i < t.length; i++) if ('+-*/'.includes(t[i]) && !/[+\-*/(,=]\s*$/.test(t.slice(0, i))) cuts.push(i);
  if (cuts.length) {
    const ops = [0, ...cuts.map((i) => i + 1)].map((from, k) => e.slice(from, cuts[k] ?? e.length));
    return ops.some((o) => { const x = typeOf(o, d); return x && (x.t === 'Series' || x.t === 'Lines'); }) ? { t: 'Series' } : null;
  }
  while (e.startsWith('(') && e.endsWith(')') && opener(e, e.length - 1) === 0) e = e.slice(1, -1).trim();
  if (e.startsWith('-')) e = e.slice(1).trim();
  const ch = chain(e, e.length);
  return ch && ch.from === 0 ? typeOfChain(ch.parts, d) : null;
}

function typeOfChain(parts: Part[], c: Ctx): T {
  const p = parts[0];
  let t: T;
  if (p.name === 'self') t = after({ t: selfType(c) }, p.suf);
  else if (handed(p.name, c)) t = after(handed(p.name, c), p.suf);
  else {
    const rhs = assigned(p.name, c), e = c.names.get(p.name);
    if (rhs) t = after(typeOf(rhs, c), p.suf);
    else if (e && p.suf[0] === 'call') t = after(gives(e.returns, e), p.suf.slice(1));
    else t = null;
  }
  for (let k = 1; k < parts.length && t; k++) t = member(t, parts[k], c);
  return t;
}

function member(t: NonNullable<T>, p: Part, c: Ctx): T {
  if (t.t === 'Lines' && t.of?.lines?.includes(p.name)) return after({ t: 'Series' }, p.suf);
  if (t.t === 'Bot' || t.t === 'Indicator') { const rhs = attr(p.name, c); if (rhs) return after(typeOf(rhs, { ...c, depth: c.depth + 1 }), p.suf); }
  const m = c.lib.types[t.t]?.members.find((x) => x.name === p.name);
  if (!m) return null;
  return m.kind === 'method' ? (p.suf[0] === 'call' ? after(gives(m.returns), p.suf.slice(1)) : null) : after(gives(m.returns), p.suf);
}

// ---- the card: what a name is, takes and gives

const el = (tag: string, cls: string, text?: string) => { const d = document.createElement(tag); d.className = cls; if (text != null) d.textContent = text; return d; };
/** Text with `code` marks, as nodes. */
function rich(text: string, cls: string) {
  const d = el('div', cls);
  text.split('`').forEach((part, i) => { if (!part) return; d.appendChild(i % 2 ? el('code', 'cm-tf-code', part) : document.createTextNode(part)); });
  return d;
}

function entryCard(e: Entry): HTMLElement {
  const d = el('div', 'cm-tf-doc');
  d.appendChild(el('div', 'cm-tf-sig', e.sig));
  if (e.title) d.appendChild(el('div', 'cm-tf-kind', `${e.title}, ${e.group}`));
  d.appendChild(rich(e.doc, 'cm-tf-text'));
  if (e.more) d.appendChild(rich(e.more.replace(/\s+/g, ' '), 'cm-tf-text'));
  if (e.params?.length) {
    const g = el('div', 'cm-tf-prm');
    for (const p of e.params) { g.appendChild(el('span', 'cm-tf-code', p.name)); g.appendChild(el('span', '', p.default)); g.appendChild(el('span', 'cm-tf-low', p.choices ? p.choices.join(' or ') : `${p.min} to ${p.max}`)); }
    d.appendChild(g);
  }
  if (e.kind === 'indicator') {
    const way = e.direction ? ' and .direction' : '';
    d.appendChild(el('div', 'cm-tf-text', e.returns === 'Lines' ? `Gives lines: ${(e.lines || []).map((n) => '.' + n).join(' ')}${way}` : 'Gives a series.'));
    if (!e.bot) d.appendChild(el('div', 'cm-tf-warn', 'A bot can not use it: it redraws old bars.'));
    else if (e.figure === false) d.appendChild(el('div', 'cm-tf-warn', 'A drawing for the chart: in a bot it has neither a figure nor a direction.'));
    if (e.notes?.length) d.appendChild(rich(e.notes.join(' '), 'cm-tf-text'));
  }
  return d;
}

function memberCard(m: Member, owner: string): HTMLElement {
  const d = el('div', 'cm-tf-doc');
  d.appendChild(el('div', 'cm-tf-sig', m.sig || m.name));
  d.appendChild(el('div', 'cm-tf-kind', owner + (m.returns ? `, gives ${/^[aeiou]/i.test(m.returns) ? 'an' : 'a'} ${m.returns === 'Series' ? 'series' : m.returns}` : '')));
  d.appendChild(rich(m.doc, 'cm-tf-text'));
  if (m.more) d.appendChild(rich(m.more.replace(/\s+/g, ' '), 'cm-tf-text'));
  return d;
}

const lineCard = (name: string, of: Entry) => { const d = el('div', 'cm-tf-doc'); d.appendChild(el('div', 'cm-tf-sig', `${of.name}(…).${name}`)); d.appendChild(el('div', 'cm-tf-text', `A line of ${of.title || of.name}, as a series.`)); return d; };

// ---- picking a name writes the call and the import

/** The names the file already takes from truefill, and where the next one goes. Null: the file imports it all. */
function importSpot(text: string, name: string): ChangeSpec | null {
  if (/^\s*from\s+truefill\s+import\s+\*/m.test(text) || /^\s*import\s+truefill\b/m.test(text)) return null;
  const one = [...text.matchAll(/^from\s+truefill\s+import\s+([^(\n]+)$/gm)], many = /^from\s+truefill\s+import\s*\(([\s\S]*?)\)/m.exec(text);
  const has = (list: string) => list.split(',').some((x) => x.trim().split(/\s+/)[0] === name);
  if (one.some((m) => has(m[1])) || (many && has(many[1]))) return null;
  if (one.length) { const m = one[one.length - 1], end = m.index! + m[0].replace(/\s+(#.*)?$/, '').length; return { from: end, insert: ', ' + name }; }
  if (many) { const body = many[1].replace(/\s+$/, ''), at = many.index! + many[0].indexOf('(') + 1 + body.length; return { from: at, insert: body.endsWith(',') ? ` ${name},` : `, ${name}` }; }
  const doc = /^\s*(?:"""[\s\S]*?"""|'''[\s\S]*?''')[ \t]*\n/.exec(text);
  return { from: doc ? doc[0].length : 0, insert: `from truefill import ${name}\n` };
}

/** Write `text` over what was typed and import `name` when the file does not yet. `call`: open its brackets, as if
 *  the person had typed `(` (so typing `)` later steps over the one the editor closed); `inside` leaves the cursor in them. */
function pick(view: EditorView, done: Completion, from: number, to: number, text: string, opts: { name?: string; call?: boolean; inside?: boolean } = {}) {
  const imp = opts.name ? importSpot(view.state.doc.toString(), opts.name) : null;
  const changes = view.state.changes(imp ? [{ from, to, insert: text }, imp] : [{ from, to, insert: text }]);
  view.dispatch({ changes, selection: { anchor: changes.mapPos(to, 1) }, userEvent: 'input.complete', annotations: pickedCompletion.of(done) });
  if (!opts.call || view.state.sliceDoc(view.state.selection.main.head, view.state.selection.main.head + 1) === '(') return;
  const open = insertBracket(view.state, '(');
  if (open) view.dispatch(open); else view.dispatch(view.state.replaceSelection('('));
  const at = view.state.selection.main.head;
  if (!opts.inside && view.state.sliceDoc(at, at + 1) === ')') view.dispatch({ selection: { anchor: at + 1 } });
}

const takes = (sig: string) => !/\(\s*\)\s*$/.test(sig);

function nameOption(e: Entry, inBot: boolean): Completion {
  const call = e.kind !== 'class' || e.name === 'Param';
  return {
    label: e.name, detail: e.kind === 'class' ? e.doc.split('. ')[0] : e.sig.slice(e.name.length) + (e.title ? '  ' + e.title : ''),
    info: () => entryCard(e), boost: inBot && !e.bot ? -60 : e.kind === 'indicator' ? 0 : 5,
    apply: (view, done, from, to) => pick(view, done, from, to, e.name, { name: e.name, call, inside: takes(e.sig) }),
  };
}

function memberOption(m: Member, owner: string): Completion {
  const call = m.kind === 'method';
  return {
    label: m.name, detail: call ? (m.sig || '').slice(m.name.length) : m.returns || '', info: () => memberCard(m, owner),
    apply: (view, done, from, to) => pick(view, done, from, to, m.name, { call, inside: takes(m.sig || '()') }),
  };
}

/** What may follow the dot after something of type `t`. */
function membersOf(t: NonNullable<T>, c: Ctx): Completion[] {
  const out: Completion[] = [], seen = new Set<string>();
  const add = (o: Completion) => { if (!seen.has(o.label)) { seen.add(o.label); out.push(o); } };
  if (t.t === 'Bot' || t.t === 'Indicator') {
    // what this class holds itself: its Params and what it set on `self`
    for (const m of c.text.matchAll(/^(?: {4}|\t)([A-Za-z_]\w*)\s*=(?!=)\s*(.+)$/gm)) add({ label: m[1], detail: m[2].split(/\s+#/)[0].slice(0, 40), boost: 20, section: { name: 'This file', rank: 0 } });
    for (const m of c.text.matchAll(/self\.([A-Za-z_]\w*)\s*=(?!=)/g)) add({ label: m[1], detail: 'set in this file', boost: 20, section: { name: 'This file', rank: 0 } });
  }
  if (t.t === 'Lines' && t.of) for (const n of t.of.lines || []) add({ label: n, detail: 'series', boost: 20, info: () => lineCard(n, t.of!), section: { name: 'Lines of ' + t.of.name, rank: 0 } });
  for (const m of c.lib.types[t.t]?.members || []) {
    if (m.write || (t.t === 'Lines' && m.name === 'direction' && t.of && !t.of.direction)) continue;
    add({ ...memberOption(m, t.t), section: { name: t.t === 'Bot' ? 'Bot' : t.t, rank: 1 } });
  }
  // in the order the library lists them (orders first), not by the alphabet
  out.forEach((o, i) => { o.boost = 60 - i; });
  return out;
}

const ctxOf = (lib: Library, names: Map<string, Entry>, state: EditorState, pos: number): Ctx => ({ lib, names, text: state.doc.toString(), pos, depth: 0 });
const quiet = (state: EditorState, pos: number) => /String|Comment/.test(syntaxTree(state).resolveInner(pos, -1).name);

function sources(lib: Library): CompletionSource[] {
  const names = new Map(lib.names.map((e) => [e.name, e]));
  const main: CompletionSource = (cx: CompletionContext): CompletionResult | null => {
    const { state, pos } = cx;
    if (quiet(state, pos)) return null;
    const line = state.doc.lineAt(pos), before = line.text.slice(0, pos - line.from), c = ctxOf(lib, names, state, pos);
    const word = /[A-Za-z_]\w*$/.exec(before)?.[0] || '', from = pos - word.length, head = before.slice(0, before.length - word.length);
    // the import line: bare names
    if (/^\s*from\s+truefill\s+import\s+[\w\s,(]*$/.test(before)) return { from, validFor: /^\w*$/, options: lib.names.map((e) => ({ label: e.name, detail: e.title || e.group, info: () => entryCard(e) })) };
    if (/^\s*(from|import)\b/.test(before)) return null;
    // after a dot: the members of what stands before it
    if (head.endsWith('.')) {
      const text = state.sliceDoc(Math.max(0, from - 2000), from - 1), ch = chain(text, text.length);
      const t = ch ? typeOfChain(ch.parts, c) : null;
      return t ? { from, validFor: /^\w*$/, options: membersOf(t, c) } : null;
    }
    // `def ` in a class: what the app calls
    const def = /^\s+def\s+$/.test(head);
    if (def) {
      const own = lib.types[selfType(c)]?.members.filter((m) => m.write) || [];
      return { from: pos - word.length - 4, validFor: /^def \w*$/, options: own.map((m) => ({ label: m.write!.replace(/:$/, ''), detail: 'the app calls it', info: () => memberCard(m, selfType(c)), apply: (v, done, f, to) => pick(v, done, f, to, m.write!) })) };
    }
    if (!word && !cx.explicit) return null;
    if (/\b(def|class|as|for|lambda)\s+$/.test(head) || /[0-9.]$/.test(head)) return null;
    const inBot = selfType(c) === 'Bot';
    return { from, validFor: /^\w*$/, options: lib.names.map((e) => nameOption(e, inBot)) };
  };
  // a word of what it does also finds it: "average" lists every average, "volume" what reads volume
  const about: CompletionSource = (cx) => {
    const { state, pos } = cx;
    if (quiet(state, pos)) return null;
    const line = state.doc.lineAt(pos), before = line.text.slice(0, pos - line.from), word = (/[A-Za-z_]\w*$/.exec(before)?.[0] || '').toLowerCase();
    if (word.length < 4 || before.slice(0, before.length - word.length).endsWith('.') || /^\s*(from|import|def|class)\b/.test(before)) return null;
    const inBot = selfType(ctxOf(lib, names, state, pos)) === 'Bot';
    const hits = lib.names.filter((e) => e.kind === 'indicator' && !e.name.includes(word) && (e.title || '').toLowerCase().includes(word));
    return hits.length ? { from: pos - word.length, filter: false, options: hits.slice(0, 30).map((e) => ({ ...nameOption(e, inBot), boost: -20 })) } : null;
  };
  // Python's own lists (names of the file, keywords, built-ins): not after a dot, and not what the library already lists
  const plain = (src: CompletionSource): CompletionSource => async (cx) => {
    const line = cx.state.doc.lineAt(cx.pos), before = line.text.slice(0, cx.pos - line.from);
    if (/\.\w*$/.test(before) || /^\s*from\s+truefill\s+import\b/.test(before)) return null;
    const r = await src(cx);
    // a name of the library comes before Python's own of the same start (`sup` is supertrend before super); a whole word still wins
    return r ? { ...r, options: r.options.filter((o) => !names.has(o.label)).map((o) => ({ ...o, boost: (o.boost || 0) - 40 })) } : r;
  };
  return [main, about, plain(localCompletionSource), plain(globalCompletion)];
}

// ---- the values of a call, while the cursor is inside its brackets

type Slot = { name: string; text: string; note?: string };

function slots(sig: string, e?: Entry): Slot[] {
  if (e?.params) return e.params.map((p) => ({ name: p.name, text: `${p.name}=${p.default}`, note: `${p.label}: ${p.choices ? p.choices.join(' or ') : `${p.min} to ${p.max}`}` }));
  const inner = sig.slice(sig.indexOf('(') + 1, sig.lastIndexOf(')')), t = top(inner), out: Slot[] = [];
  let from = 0;
  for (let i = 0; i <= t.length; i++) if (i === t.length || t[i] === ',') { const text = inner.slice(from, i).trim(); if (text && text !== '*') out.push({ name: text.replace(/^\*+/, '').split('=')[0].trim(), text }); from = i + 1; }
  return out;
}

function callAt(state: EditorState, pos: number): { callee: string; idx: number; open: number; first: string; cur: string } | null {
  for (let n: any = syntaxTree(state).resolveInner(pos, -1); n; n = n.parent) {
    if (n.name !== 'ArgList' || n.from >= pos || n.parent?.name !== 'CallExpression') continue;
    if (state.sliceDoc(n.to - 1, n.to) === ')' && pos >= n.to) continue;
    let idx = 0, firstEnd = -1, start = n.from + 1;
    for (let ch = n.firstChild; ch; ch = ch.nextSibling) if (ch.name === ',' && ch.to <= pos) { if (!idx) firstEnd = ch.from; idx++; start = ch.to; }
    return { callee: state.sliceDoc(n.parent.from, n.from).trim(), idx, open: n.from, first: state.sliceDoc(n.from + 1, firstEnd >= 0 ? firstEnd : pos), cur: state.sliceDoc(start, pos) };
  }
  return null;
}

function callTip(lib: Library, names: Map<string, Entry>, state: EditorState): Tooltip | null {
  const sel = state.selection.main;
  if (!sel.empty) return null;
  const at = callAt(state, sel.head);
  if (!at) return null;
  const c = ctxOf(lib, names, state, sel.head), ch = chain(at.callee, at.callee.length);
  if (!ch || ch.from !== 0) return null;
  let sig = '', doc = '', e: Entry | undefined;
  const last = ch.parts[ch.parts.length - 1];
  if (ch.parts.length === 1) { e = names.get(last.name); if (!e || assigned(last.name, c)) return null; sig = e.sig; doc = e.doc; }
  else { const t = typeOfChain(ch.parts.slice(0, -1), c), m = t ? lib.types[t.t]?.members.find((x) => x.name === last.name && x.kind === 'method') : null; if (!m) return null; sig = m.sig || ''; doc = m.doc; }
  if (e?.kind === 'class' && e.name !== 'Param') return null;
  let list = slots(sig, e), idx = at.idx;
  // an indicator may be handed a series first: then its own values start one place later
  const lead = e?.kind === 'indicator' && at.first.trim() ? typeOf(at.first, c) : null;
  if (lead && (lead.t === 'Series' || lead.t === 'Lines')) list = [{ name: 'series', text: 'series', note: 'The series to compute it on, instead of the price.' }, ...list];
  const key = /^\s*([A-Za-z_]\w*)\s*=(?!=)/.exec(at.cur)?.[1], star = list.findIndex((s) => s.text.startsWith('*'));
  if (key && list.some((s) => s.name === key)) idx = list.findIndex((s) => s.name === key);
  else if (star >= 0 && idx >= star) idx = star;
  return {
    pos: at.open, above: true, arrow: false,
    create: () => {
      const d = el('div', 'cm-tf-doc cm-tf-call'), s = el('div', 'cm-tf-sig');
      s.appendChild(document.createTextNode(sig.slice(0, sig.indexOf('(') + 1)));
      list.forEach((p, i) => { if (i) s.appendChild(document.createTextNode(', ')); s.appendChild(el(i === idx ? 'b' : 'span', i === idx ? 'cm-tf-now' : '', p.text)); });
      s.appendChild(document.createTextNode(')'));
      d.appendChild(s);
      if (list[idx]?.note) d.appendChild(el('div', 'cm-tf-text', list[idx].note));
      d.appendChild(rich(doc, 'cm-tf-text cm-tf-low'));
      return { dom: d };
    },
  };
}

/** The card of the name under the pointer. */
function hover(lib: Library, names: Map<string, Entry>) {
  return hoverTooltip((view, pos) => {
    const state = view.state, w = state.wordAt(pos);
    if (!w || quiet(state, pos)) return null;
    const name = state.sliceDoc(w.from, w.to), c = ctxOf(lib, names, state, pos);
    let dom: HTMLElement | null = null;
    if (state.sliceDoc(w.from - 1, w.from) === '.') {
      const text = state.sliceDoc(Math.max(0, w.from - 2000), w.from - 1), ch = chain(text, text.length), t = ch ? typeOfChain(ch.parts, c) : null;
      const m = t ? lib.types[t.t]?.members.find((x) => x.name === name) : null;
      if (t && m) dom = memberCard(m, t.t);
      else if (t?.t === 'Lines' && t.of?.lines?.includes(name)) dom = lineCard(name, t.of);
    } else {
      const e = names.get(name);
      if (e && !assigned(name, c)) dom = entryCard(e);
    }
    return dom ? { pos: w.from, end: w.to, above: true, create: () => ({ dom: dom! }) } : null;
  }, { hoverTime: 350 });
}

/** The editor's suggestions. Without the library's description it is Python's plain list. */
export function suggest(lib: Library | null): Extension {
  if (!lib) return autocompletion();
  const names = new Map(lib.names.map((e) => [e.name, e]));
  const tip = StateField.define<Tooltip | null>({
    create: (state) => callTip(lib, names, state),
    update: (v, tr) => (tr.docChanged || tr.selection ? callTip(lib, names, tr.state) : v),
    provide: (f) => showTooltip.from(f),
  });
  return [autocompletion({ override: sources(lib), icons: false, maxRenderedOptions: 60 }), tip, hover(lib, names)];
}
