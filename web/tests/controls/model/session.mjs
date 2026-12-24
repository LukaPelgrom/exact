// The web control session as a small machine (LLP 1172.011.000 §2 to §5).
//
// A world holds the app's slots and, for each control, the facts §2 names. `apply` runs one event
// and leaves the world settled. Nothing here reads a DOM: the platform's part of an event (the
// host value it sets, the notifications it sends, what it remembers for a later `change`) is
// stated beside the page's part, and a comment marks which is which.

// The default words are the decisions in §9; a sequence states the result under
// another word where the decision changes it.
export const RULE = {
  early: 'deliver',       // D1 text changed before activation: 'deliver' | 'keep' | 'write'
  restored: 'write',      // D2 a discrete control changed before activation: 'write' | 'deliver'
  by: 'kind',             // D1, D2 chosen by the control's 'kind', or by the 'navigation': fresh delivers every kind, a reload or a return writes every kind
  returned: 'deliver',    // D2 what the browser restored after a return through history: 'deliver' | 'write' | 'leave'
  equal: 'keep',          // D3 an accepted turn leaves a drafted control's bound value equal: 'keep' | 'write'
  lone: 'focus',          // D4 an input on an unfocused field only a change reader reads: 'deliver' | 'wait' | 'write' | 'focus' (no undelivered edit outlives focus)
  unread: 'atOnce',       // D5 an edit to a bound discrete control nothing reads: 'atOnce' | 'nextTurn' | 'keep'
  unreadText: 'readonly', // D5 the same for text: 'readonly' | 'atOnce' | 'nextTurn' | 'keep' (the native draft, until the binding changes)
  reset: 'adopt',         // D6 after a form's native reset: 'adopt' (the slots take the defaults, in one turn) | 'write' | 'leave'
  freezeDraft: 'end',     // A kept document ends its open offers at pagehide.
  late: 'drop',           // D7 a change whose edit was cancelled or written over: 'drop' | 'deliver'
  gate: 'door',           // D8 a text notification on a disabled or covered field: 'door' | 'open'
  draft: 'retire',        // D10 a turn writes over a typed draft: its offer is 'retire'd | 'keep't for the blur's change
  hold: 'differs',        // D11 writes wait at activation for a focused field whose text 'differs' from its markup, which is told at once; or for every 'focused' field, told at its first event
  order: 'focus',         // D12 early edits are delivered in document order with the 'focus'ed field last, or in plain 'document' order
  // Not decisions: each names a part of the rule that a seeded fault in check.mjs switches off.
  token: true, settleRefused: true, compare: 'published', postpone: true, readFirst: true, defaults: 'cold', edges: true,
};
export const rules = (words) => ({ ...RULE, ...words });

const tidy = (n) => Number(n.toFixed(9));
// The platform's reading of a value written to a control: what the host value becomes.
export function norm(c, v) {
  if (c.kind === 'checkbox') return v === true;
  if (c.kind === 'select') return c.options.includes(v) ? v : '';
  if (c.kind !== 'range') return String(v);
  const { min = 0, max = 100, step = 1 } = c;
  let n = Number(v);
  if (!Number.isFinite(n)) n = max < min ? min : min + (max - min) / 2;
  n = Math.min(Math.max(n, min), Math.max(max, min));
  return step === 'any' ? n : tidy(min + Math.round((n - min) / step) * step);
}

export const has = (c, kind) => Object.hasOwn(c.on, kind);
// A reader receives the control's value; a press, key or blur handler does not.
export const read = (c) => has(c, 'input') || has(c, 'change');
// The page keeps no record of a control with no value, or with a constant one that nothing reads. A press on a
// checkbox, range or select still writes, and so does a select whose place in the page can change (§7).
const plain = (c) => c.unbound || (c.literal !== undefined && !read(c) && (c.kind === 'text' || !has(c, 'press') && !(c.kind === 'select' && c.moves)));
// The door every delivery passes: mounted, enabled, and in a pane that can act.
export const usable = (c) => c.mounted && c.enabled && c.shown;
// The app's value for a control: a slot, a literal, or a value derived from slots.
export function bound(w, c) {
  if (c.unbound) return undefined;
  if (typeof c.derive === 'function') return c.derive(w.slots);
  if (c.derive) return String(Math.min(w.slots[c.derive[1]], c.derive[2])); // ['cap', slot, n]
  return c.literal !== undefined ? c.literal : w.slots[c.bind];
}
// What shapes the platform's reading besides the value: a range's constraints, a select's options.
const shape = (c) => (c.kind === 'range' ? [c.min, c.max, c.step].join() : c.kind === 'select' ? c.options.join() : '');
// A person cannot edit a bound text field that nothing can receive from (D5, 'readonly').
// An authored `editable` decides it for its own field.
const readonly = (w, c) => c.kind === 'text' && !read(c) && (c.editable === false || (!plain(c) && w.rules.unreadText === 'readonly' && c.editable !== true));
// An undelivered edit that something will still deliver: a change reader's draft, or the text of
// a field that was focused at activation, which its next event accounts for.
export const awaited = (c) => (c.pending && has(c, 'change')) || c.hold;
const all = (w) => Object.values(w.controls);
// A person's edit is offered: a change that follows commits this value, whatever the control shows by then.
const offered = (w, c) => Object.assign(c, { pending: true, commit: true, offer: c.host, ended: null, silent: false, edit: ++w.edits });
// The edit ends with no change of its own.
const retire = (c, how) => Object.assign(c, { ended: c.commit ? how : c.ended, commit: false, offer: undefined, pending: false });
// Platform: a person edited the text.
const typed = (c, before) => { if (!c.dirty) Object.assign(c, { dirty: true, base: before }); };
const live = (w) => w.phase === 'active';
// Platform: whether the control sends change when its focus leaves.
const due = (c) => (c.kind === 'text' ? c.dirty && c.host !== c.base : c.kind === 'range' && c.moved);

function mount(w, c) {
  Object.assign(c, {
    mounted: true, enabled: c.disabled !== true, shown: true, focus: false,
    published: bound(w, c), shape: shape(c),
    // Platform: a text field sends change when focus leaves if a person edited it (`dirty`) and its
    // value is not the one before their first edit (`base`). A range sends change when its thumb is
    // released, its focus leaves or it is disabled, if a drag sent input since its last change (`moved`).
    dirty: false, base: undefined, moved: false, composing: null, gesture: null,
    // Page: an undelivered edit, an edit whose change has not arrived, a postponed write, the
    // provisional hold on a field focused at activation, a control marked for the next turn.
    pending: false, commit: false, owed: false, hold: false, stale: false,
    // Page: the value the edit that awaits its change offered, and how the last such edit ended
    // without one ('cancelled' or 'superseded').
    offer: undefined, ended: null,
    silent: false, before: undefined, edit: 0,
  });
  c.host = c.cold = c.cold0 = c.unbound ? '' : norm(c, bound(w, c));
}

// `touch` says the world's drags are touches, which take no focus and which the platform can cancel.
export function world({ slots = {}, controls = {}, rules: words = RULE, touch = false } = {}) {
  const w = {
    rules: words, touch, phase: 'cold', navigation: 'navigate', slots: structuredClone(slots), initial: structuredClone(slots), resumed: null,
    controls: {}, edges: {}, marked: new Set(), tasks: [], edits: 0, acting: null, delivered: [], ran: [], sent: [], broken: [],
    work: { reads: 0, writes: 0, visits: 0, turns: 0 },
  };
  for (const [name, spec] of Object.entries(controls)) {
    const c = w.controls[name] = { name, kind: 'text', on: {}, ...spec };
    if (c.kind === 'select') c.options ??= ['a', 'b', 'c'];
    if (!c.unbound && c.bind === undefined && c.literal === undefined && !c.derive) c.bind = name;
    if (c.absent) Object.assign(c, { mounted: false, enabled: true, shown: true, focus: false, pending: false, commit: false, owed: false, hold: false, composing: null, gesture: null });
    else mount(w, c);
    if (c.unbound) continue;
    // A binding edge: the slots a control's value is computed from name the control.
    for (const slot of c.derive ? (typeof c.derive === 'function' ? c.reads ?? [] : [c.derive[1]]) : c.literal !== undefined ? [] : [c.bind]) (w.edges[slot] ??= []).push(c);
  }
  return w;
}

// ---- The three write moments (§4).

// The page writes the host value from the bound value and records what it published. An open
// composition, or a field that may hold one, postpones the write to its end.
function write(w, c, moment) {
  if (!c.mounted || plain(c)) return;
  if (c.composing || c.hold) {
    // The accepted binding is recorded now; only the write to the control waits.
    if (w.rules.postpone) { Object.assign(c, { owed: true, published: bound(w, c), shape: shape(c) }); return; }
    w.broken.push(`C4 a write reached ${c.name} during its composition`);
    c.composing = null; c.hold = false;
  }
  if (moment === 3) retire(c, 'cancelled'); // The platform ended the edit: nothing is left to deliver.
  if (moment === 2 && awaited(c)) w.broken.push(`C1 moment 2 wrote over ${c.name}'s undelivered edit`);
  const b = bound(w, c), v = norm(c, b);
  if (c.host !== v) { c.host = v; w.work.writes++; }
  // The control's own turn does not end the wait for its change. Another turn's write supersedes
  // a typed draft, which was the field's text; a held thumb or an open list is still the person's,
  // and its change will commit what it offered.
  const held = moment === 1 && c.commit && (c.gesture || (c.kind === 'text' && w.rules.draft === 'keep'));
  if (moment !== 3 && w.acting !== c && !held) retire(c, 'superseded');
  else if (!held) c.pending = false;
  Object.assign(c, { published: b, shape: shape(c), owed: false, stale: false, silent: false });
  if (w.rules.defaults === 'published') c.cold = v; // Seeded fault: the reset default follows the page.
}

// Moment 1. An accepted turn's changed slots name the controls bound to them, through the binding
// edges; each named control compares its bound value with its record. No other control is looked at.
function visit(w, c, origin) {
  if (!c.mounted || !c.shown) return;
  w.work.visits++;
  const b = bound(w, c);
  let moved = b !== c.published || shape(c) !== c.shape;
  if (w.rules.compare === 'live') { w.work.reads++; moved = c.host !== norm(c, b); } // Seeded fault.
  if (!moved && !c.stale && !(w.rules.equal === 'write' && c.pending && c !== origin)) return;
  w.marked.delete(c);
  // The app took what its own control shows: the record moves and the control is not written.
  if (c === origin && c.host === norm(c, b) && !c.owed) { c.published = b; c.shape = shape(c); c.stale = false; return; }
  write(w, c, 1);
}
function turn(w, writes, origin) {
  w.work.turns++;
  if (writes === null) return;
  // An assignment of the value a slot already has changes nothing, unless D3 says a draft is written over.
  const slots = Object.keys(writes).filter((slot) => w.slots[slot] !== writes[slot] || w.rules.equal === 'write');
  Object.assign(w.slots, writes);
  const named = new Set(slots.flatMap((slot) => w.edges[slot] ?? []));
  for (const c of w.marked) named.add(c); // D5 'nextTurn': the controls an unread edit marked.
  if (!w.rules.edges) for (const c of all(w)) named.add(c); // Seeded fault: every control is looked at.
  for (const c of named) visit(w, c, origin);
}

// Moment 2: the origin shows the accepted value again, unless its edit is still to be delivered.
function settle(w, c) {
  if (!c.mounted || plain(c) || awaited(c)) return;
  w.work.visits++; w.work.reads++;
  if (c.owed || c.host !== norm(c, bound(w, c))) write(w, c, 2);
}

// An edit nothing can receive has nothing to deliver: moment 3 at once (D5).
function unread(w, c) {
  if (plain(c)) return;
  const word = c.kind === 'text' ? w.rules.unreadText : w.rules.unread;
  if (word === 'keep' || c.editable === true) return; // A field its author made editable keeps its native draft.
  if (word === 'nextTurn') { c.stale = true; w.marked.add(c); return; }
  w.work.visits++;
  write(w, c, 3);
}

// ---- Deliveries.

// A handler's result: the slots an accepted turn writes, or null for a refusal.
function result(w, c, kind, value) {
  const h = c.on[kind], slot = c.bind, payload = kind === 'input' || kind === 'change';
  if (typeof h === 'function') { try { return h(value, w.slots) ?? null; } catch { return null; } }
  if (h === 'refuse' || h === 'throw') return null;
  const [word, a, b] = Array.isArray(h) ? h : [h];
  if (word === 'store') return { [a]: value };
  if (word === 'also') return { ...(payload && slot ? { [slot]: value } : {}), [a]: b };
  if (h === 'keep' || !slot) return {};
  if (h === 'accept') return payload ? { [slot]: value } : {};
  if (word === 'set') return { [slot]: a };
  if (word === 'cap') return { [slot]: Math.min(value, a) };
  if (word === 'gone' || word === 'lock') return payload ? { [slot]: value } : {};
  throw Error('unknown handler ' + JSON.stringify(h));
}

// One of the control's own handlers receives one notification: a turn.
function own(w, c, kind, value) {
  if (kind === 'input' || kind === 'change') {
    w.work.reads++;
    if (!usable(c) && w.rules.gate === 'door') w.broken.push(`C11 ${c.name} received ${kind} through a closed door`);
    c.pending = false;
  }
  const outcome = result(w, c, kind, value);
  w.ran.push({ control: c.name, kind, value, accepted: outcome !== null });
  if (kind === 'input' || kind === 'change') w.delivered.push({ control: c.name, kind, value, edit: c.edit });
  turn(w, outcome, c);
  const h = c.on[kind];
  if (h?.[0] === 'gone') apply(w, ['remove', c.name]);
  if (h?.[0] === 'lock') c.enabled = false;
}

// One platform action and the notifications it sends, in the platform's order. The origin settles
// once, after the last notification; a control that stops being usable midway drops the rest.
// `sent` is false when the caller has already recorded what the platform sent.
function action(w, c, kinds, value = c.host, forced = false, sent = true) {
  if (sent) w.sent.push(...kinds.filter((k) => k === 'input' || k === 'change').map((k) => [c.name, k, value]));
  if (kinds.includes('change')) c.dirty = c.moved = false;
  if (!live(w)) return; // Platform: the change was sent to nobody.
  const outer = w.acting;
  w.acting = c;
  let dropped = false, ran = false;
  for (const kind of kinds) {
    const open = forced && c.kind === 'text' && w.rules.gate === 'open' ? c.mounted : usable(c);
    if (!open) { dropped = true; break; }
    let v = value;
    if (kind === 'change') {
      c.dirty = false;
      if (c.commit) { v = c.offer; Object.assign(c, { commit: false, offer: undefined }); } // The offered value, not what the control shows now.
      else if (c.ended) { if (w.rules.late === 'drop') continue; v = c.host; } // Its edit was cancelled or written over.
      else { v = c.host; c.edit = ++w.edits; } // A change with no input before it: the control is read once.
    }
    if (has(c, kind)) { own(w, c, kind, v); ran = true; }
  }
  const edits = kinds.includes('input') || kinds.includes('change');
  if (dropped) { retire(c, 'cancelled'); settle(w, c); }
  else if (edits && !read(c) && !ran) unread(w, c);
  else if (kinds.includes('input') && c.kind === 'text' && !c.focus && c.pending && !has(c, 'input')) {
    // D4. Nothing later ends an edit made to a field without focus.
    if (w.rules.lone === 'deliver' || w.rules.lone === 'focus') { Object.assign(c, { commit: false, offer: undefined, dirty: false }); own(w, c, 'change', value); settle(w, c); }
    else if (w.rules.lone === 'write') write(w, c, 3);
  } else if (c.composing) { /* Moment 2 waits for the composition's end. */ }
  else if (w.rules.settleRefused || c.host === norm(c, bound(w, c))) settle(w, c);
  if (c.owed && !c.composing && !c.hold) write(w, c, 1);
  w.acting = outer;
}

// The platform changes the host value and notifies.
function edit(w, c, value, fires, forced = false) {
  if (!forced && (!usable(c) || readonly(w, c))) return;
  if (c.composing) endComposition(w, c, true);
  c.hold = false; // The page has seen an ordinary edit: no composition was open.
  if (c.kind === 'text' && c.focus) typed(c, c.host);
  c.host = norm(c, value);
  offered(w, c);
  action(w, c, fires, c.host, forced);
}

// The first own event of a field that was focused at activation ends its hold.
function resume(w, c) {
  if (!c.hold) return;
  c.hold = false;
  if (c.pending && has(c, 'input')) { offered(w, c); action(w, c, ['input'], c.host, false, false); } // The text typed before activation.
  else if (c.owed) write(w, c, 1);
}

// A composition's text reaches an `input` reader as it changes (LLP 1172.015 E9): `heard` is the
// text the reader was last told, so the commit's own input, which repeats it, tells nobody twice.
function composed(w, c) {
  const k = c.composing;
  if (!live(w) || !has(c, 'input') || c.host === k.heard) return;
  offered(w, c);
  action(w, c, ['input'], c.host, false, false);
  if (c.composing) c.composing.heard = c.host;
}

function endComposition(w, c, committed) {
  const k = c.composing;
  if (!committed) c.host = k.base; // Platform: the marked text goes; a selection it replaced stays replaced.
  const changed = c.host !== k.before;
  if (live(w) && has(c, 'input')) {
    composed(w, c); // What the platform left is an edit if the reader has not heard it.
    if (changed) typed(c, k.before);
    Object.assign(c, { composing: null, hold: false });
    if (c.host === norm(c, bound(w, c))) c.owed = false;
    settle(w, c); // Moment 2, for the whole composition.
    if (c.owed) write(w, c, 1);
    return;
  }
  Object.assign(c, { composing: null, hold: false });
  if (!read(c) && c.owed && live(w)) { write(w, c, 1); return; }
  if (!changed) {
    // Cancelling marked text ends the composition, not an earlier draft.
    c.pending = k.pending;
    if (c.owed && live(w)) write(w, c, 1);
    return;
  }
  typed(c, k.before);
  offered(w, c);
  if (live(w)) action(w, c, ['input'], c.host, false, false);
}

// The platform ended a gesture with no change to send. The write waits for the task after the
// platform's own reversion, and belongs to the edit that was cancelled.
function cancelGesture(w, c) {
  c.gesture = null;
  retire(c, 'cancelled');
  if (live(w)) w.tasks.push({ name: c.name, edit: c.edit });
}

function activate(w) {
  w.phase = 'active';
  if (w.resumed) Object.assign(w.slots, w.resumed);
  // Every live value is read before a delivery's turn can repaint a sibling.
  const deliveries = [], last = [];
  const deliver = ([c, kinds, value]) => {
    offered(w, c);
    c.offer = value;
    if (c.hold) typed(c, c.cold); // Platform: the field was edited while it had focus, so its blur sends change.
    action(w, c, kinds, value, false, false);
  };
  for (const c of all(w)) {
    if (!c.mounted || plain(c)) continue;
    const b = bound(w, c), value = c.host;
    w.work.reads++; w.work.visits++;
    Object.assign(c, { published: b, shape: shape(c) });
    // A composition may be open in a focused field, and the page cannot ask. D11: writes wait for
    // every focused field, or only for one whose text is not its markup's (marked text changes it).
    if (c.kind === 'text' && c.focus && (w.rules.hold === 'focused' || value !== c.cold)) c.hold = true;
    if (value === norm(c, b)) { c.pending = false; continue; } // The app already holds it.
    if (value === c.cold) { write(w, c, 1); continue; } // Untouched: the bound value.
    if (c.hold && (w.rules.hold === 'focused' || !has(c, 'input') || w.rules.early !== 'deliver' || w.rules.by === 'navigation')) { c.pending = true; continue; }
    // D11 'differs': the focused field's text is told now, to its input reader; its change comes with its blur.
    if (c.hold) { last.push([c, ['input'], value]); continue; }
    const discrete = c.kind !== 'text';
    const fresh = w.navigation === 'navigate' ? 'deliver' : 'write';
    const word = !read(c) ? 'write' : w.rules.by === 'navigation' ? fresh : discrete ? w.rules.restored : w.rules.early;
    if (word === 'write') { c.pending = false; write(w, c, 3); continue; }
    if (word === 'keep') { c.pending = true; continue; }
    const kinds = discrete || (has(c, 'input') && has(c, 'change')) ? ['input', 'change'] : has(c, 'input') ? ['input'] : ['change'];
    if (w.rules.readFirst) deliveries.push([c, kinds, value]); else deliver([c, kinds, c.host]);
  }
  // D12: the focused field was edited last, so it is told last; document order knows no order of edits.
  (w.rules.order === 'focus' ? [...deliveries, ...last] : [...deliveries, ...last].sort((x, y) => all(w).indexOf(x[0]) - all(w).indexOf(y[0]))).forEach(deliver);
}

// The new document of a return through history is shown. The browser has by now given each control
// what it held when the page was left, with no notification: one read of each finds them (D2).
function shown(w) {
  if (w.rules.returned === 'leave') { for (const c of all(w)) if (c.mounted && c.host !== norm(c, bound(w, c))) c.silent = true; return; }
  const deliveries = [];
  for (const c of all(w)) {
    if (!c.mounted || plain(c)) continue;
    w.work.reads++; w.work.visits++;
    if (c.host === norm(c, bound(w, c)) || c.pending || c.hold || c.composing || c.gesture) continue;
    if (w.rules.returned === 'write' || !read(c)) { write(w, c, 3); continue; }
    deliveries.push([c, c.kind !== 'text' || (has(c, 'input') && has(c, 'change')) ? ['input', 'change'] : has(c, 'input') ? ['input'] : ['change'], c.host]);
  }
  if (w.rules.order === 'focus') deliveries.sort(([a], [b]) => Number(a.focus) - Number(b.focus));
  for (const [c, kinds, value] of deliveries) { offered(w, c); c.offer = value; action(w, c, kinds, value, false, false); }
}

// Kinds of edit by the notifications the platform sends with them (§3). The first group needs
// focus; `drop`, `autofill` and `fill` (an extension that announces only input) do not.
const EDITS = {
  type: ['input'], paste: ['input'], undo: ['input'], redo: ['input'], spellcheck: ['input'], speech: ['input'], datalist: ['input'],
  drop: ['input'], fill: ['input'], autofill: ['input', 'change'],
};
const UNFOCUSED = ['drop', 'fill', 'autofill'];
const TURNS = ['turn', 'timer', 'reply', 'route', 'other'];

// Runs one event: `[kind, control, value, more]`. An event the platform would not produce in the
// current state (a key in a removed field) is ignored, so a walk may hold any event anywhere.
export function apply(w, [kind, name, a, b]) {
  const c = w.controls[name];
  if (kind === 'activate') { if (w.phase === 'cold') activate(w); return; }
  if (kind === 'freeze') {
    if (!live(w)) return;
    // A kept document ends its outstanding offers before it is frozen.
    for (const each of all(w)) {
      const offer = each.commit && has(each, 'change') && (each.kind !== 'text' || w.rules.freezeDraft === 'end');
      if (each.mounted && (each.gesture || offer)) { each.gesture = null; w.work.visits++; write(w, each, 3); }
    }
    w.tasks = [];
    w.phase = 'frozen';
    return;
  }
  if (kind === 'thaw') { if (w.phase === 'frozen') w.phase = 'active'; return; }
  if (kind === 'reload') {
    // A new document: the slots start again, the markup is rendered from them, and a routed
    // page's kept values (`name`) arrive before the first patch.
    Object.assign(w, { slots: structuredClone(w.initial), tasks: [], phase: 'cold', navigation: 'reload', resumed: name ?? null, acting: null, sent: [], delivered: [], ran: [] });
    for (const each of all(w)) if (!each.absent) mount(w, each);
    return;
  }
  if (kind === 'return') {
    // Platform: a return through history to a page the browser did not keep. The document is new
    // and its script activates it; after `load` and before `pageshow` each control is given what
    // it held when the page was left, typed or written, with no notification.
    const held = all(w).filter((each) => each.mounted && !each.unrestored && each.host !== each.cold0).map((each) => [each, each.host]);
    const active = w.phase !== 'cold';
    apply(w, ['reload', name]);
    w.navigation = 'back_forward';
    if (active) activate(w);
    for (const [each, value] of held) if (each.mounted) each.host = norm(each, value);
    if (w.controls[a]?.mounted) w.controls[a].focus = true;
    if (active) shown(w);
    return;
  }
  if (w.phase === 'frozen') return;
  if (TURNS.includes(kind)) { if (live(w)) turn(w, name === 'refuse' ? null : name ?? {}, null); return; }
  if (kind === 'task') {
    for (const t of w.tasks.splice(0)) {
      const q = w.controls[t.name];
      if (!q.mounted) continue;
      if (w.rules.token && q.edit !== t.edit) continue; // A newer edit owns the control.
      if (q.edit !== t.edit && q.pending) w.broken.push(`C10 a cancelled gesture's write reached ${q.name}'s newer edit`);
      w.work.visits++;
      write(w, q, 3);
    }
    return;
  }
  if (kind === 'windowblur') {
    for (const each of all(w)) {
      if (!each.mounted) continue;
      // Platform: a held thumb is released where it is, which sends change, and the focused field is sent blur.
      if (each.gesture === 'drag') apply(w, ['up', each.name]);
      if (each.focus) apply(w, ['blur', each.name]);
    }
    return;
  }
  if (kind === 'reset') {
    const adopted = {};
    for (const each of all(w)) {
      if (!each.mounted || (name && each.form !== name)) continue;
      // Platform: every control of the form takes its default, and no input or change is sent.
      Object.assign(each, { host: each.cold, composing: null, dirty: false, gesture: null, hold: false });
      retire(each, 'cancelled');
      if (!live(w)) continue;
      if (w.rules.reset === 'leave') { if (each.host !== norm(each, bound(w, each))) each.silent = true; continue; }
      // 'adopt': the reset is the form's edit, and a control's slot takes its default; a literal or derived value is written back.
      if (w.rules.reset === 'adopt' && each.bind !== undefined && !each.derive && each.literal === undefined) { adopted[each.bind] = each.cold; continue; }
      w.work.visits++; write(w, each, 3);
    }
    if (live(w) && Object.keys(adopted).length) turn(w, adopted, null);
    return;
  }
  if (!c) throw Error(`no control ${name} for ${kind}`);
  if (kind === 'mount') { if (!c.mounted) mount(w, c); return; }
  if (!c.mounted) return;
  if (kind in EDITS) {
    if (c.kind !== 'text') throw Error(`${kind} edits text`);
    if (c.focus || UNFOCUSED.includes(kind)) edit(w, c, a, b ?? EDITS[kind]);
    return;
  }
  switch (kind) {
    // Platform: a value that arrives with no notification (a script, some password managers).
    case 'silent': case 'written': Object.assign(c, { host: norm(c, a), silent: true }); return;
    // Platform, emulated: a value that is there before the page's script and was sent to nobody.
    case 'restore': if (w.phase === 'cold') c.host = norm(c, a); return;
    // An input sent to a field a person could not edit (a script, an agent's `type`).
    case 'synthetic': edit(w, c, a, ['input'], true); return;
    case 'focus':
      if (!usable(c) || c.focus) return;
      for (const each of all(w)) if (each.focus) apply(w, ['blur', each.name]);
      Object.assign(c, { focus: true, dirty: false });
      if (c.kind === 'text') Object.assign(c, { edit: ++w.edits, ended: null });
      return;
    case 'blur': {
      if (!c.focus) return;
      c.focus = false;
      if (c.composing) endComposition(w, c, true); // Platform: marked text is committed when focus leaves.
      if (live(w)) resume(w, c);
      const sends = due(c);
      action(w, c, sends ? ['change', 'blur'] : ['blur']); // A drag goes on after its range loses focus.
      c.dirty = false;
      // D4 'focus': the platform sent no change, so an offer still waiting would outlive the field's focus.
      if (!sends && live(w) && w.rules.lone === 'focus' && c.kind === 'text' && c.commit && !c.composing) { retire(c, 'cancelled'); settle(w, c); }
      return;
    }
    case 'key': if (c.focus && !c.composing) { if (live(w)) resume(w, c); action(w, c, ['key']); } return;
    case 'press': action(w, c, ['press']); return;
    case 'click':
      if (!usable(c) || c.kind !== 'checkbox') return;
      c.host = !c.host;
      offered(w, c);
      action(w, c, ['press', 'input', 'change']);
      return;
    case 'pick': // A committed choice: a select's option, a range's arrow key.
      if (!usable(c) || c.kind === 'text' || norm(c, a) === c.host) return; // Platform: choosing the value it has sends nothing.
      Object.assign(c, { host: norm(c, a), gesture: null });
      offered(w, c);
      action(w, c, ['input', 'change']);
      return;
    case 'offer': case 'down': case 'move': { // An offered value: a select's open list, a range's drag.
      const wanted = kind === 'offer' ? 'select' : 'range';
      if (!usable(c) || c.kind !== wanted || (kind === 'move' && c.gesture !== 'drag')) return;
      if (kind === 'down' && !c.focus && !w.touch) apply(w, ['focus', name]); // Platform: a mouse press takes focus.
      if (!c.gesture) c.before = c.host;
      c.gesture = kind === 'offer' ? 'popup' : 'drag';
      if (norm(c, a) === c.host) return; // Platform: a thumb held where it is sends nothing.
      Object.assign(c, { host: norm(c, a), moved: true });
      offered(w, c);
      action(w, c, ['input']);
      return;
    }
    case 'up': case 'change':
      if (kind === 'up' && c.gesture !== 'drag') return;
      c.gesture = null;
      if (kind === 'up' && !c.moved) return; // Platform: a release sends change only after an input.
      action(w, c, ['change']);
      return;
    case 'cancel': if (c.gesture === 'drag') cancelGesture(w, c); return; // Platform: the thumb stays where it was dragged.
    case 'escape': if (c.gesture === 'popup') { c.host = c.before; cancelGesture(w, c); } return; // Platform: the select reverts.
    case 'compose': {
      if (!usable(c) || !c.focus || c.kind !== 'text' || readonly(w, c)) return;
      if (!c.composing) c.composing = { before: c.host, heard: live(w) && !c.pending ? c.host : null, base: b ? c.host.replace(b, '') : c.host, at: b ? c.host.indexOf(b) : c.host.length, pending: c.pending, dirty: c.dirty };
      const { base, at } = c.composing;
      c.host = base.slice(0, at) + a + base.slice(at);
      w.sent.push([c.name, 'input', c.host]); // Platform: each update sends input.
      if (live(w)) c.hold = false; // The page has now seen the composition.
      composed(w, c);
      return;
    }
    // Platform: a commit sends input again with the committed text; a cancel sends it for the removal.
    case 'commit': if (c.composing) { w.sent.push([c.name, 'input', c.host]); endComposition(w, c, true); } return;
    case 'abandon': if (c.composing) { w.sent.push([c.name, 'input', c.composing.base]); endComposition(w, c, false); } return;
    case 'remove':
      // Platform: a focused, edited field is sent change as it goes. Nobody receives it (C9).
      if (c.focus && due(c)) w.sent.push([c.name, 'change', c.host]);
      Object.assign(c, { mounted: false, focus: false, pending: false, commit: false, offer: undefined, ended: null, dirty: false, composing: null, owed: false, hold: false, gesture: null, stale: false });
      w.marked.delete(c);
      w.tasks = w.tasks.filter((t) => t.name !== c.name);
      return;
    case 'cover': { // A route turn covers the pane. Platform: focus leaves it, and a drag ends.
      if (!c.shown) return;
      c.shown = false;
      if (c.gesture) { c.gesture = null; if (live(w)) { w.work.visits++; write(w, c, 3); } else retire(c, 'cancelled'); }
      if (c.focus) apply(w, ['blur', c.name]);
      return;
    }
    case 'uncover':
      c.shown = true;
      if (live(w)) visit(w, c, null);
      return;
    case 'disable': case 'enable':
      c.enabled = kind === 'enable';
      if (live(w)) w.work.turns++;
      if (c.enabled) return;
      // Platform: focus leaves a disabled control and a drag on it ends; it sends change if one is due, and the door is closed to it.
      if (c.focus || c.gesture === 'drag') { c.focus = false; if (due(c)) action(w, c, ['change']); c.dirty = c.moved = false; }
      if (!live(w)) return;
      // The turn that disables a control visits it: an edit it holds has nothing left to deliver.
      if (c.pending || c.gesture) { c.gesture = null; w.work.visits++; write(w, c, 3); }
      return;
    case 'bounds': case 'options':
      if (kind === 'bounds') Object.assign(c, a); else c.options = a;
      c.host = norm(c, c.host); // Platform: the control reads its value again under the new shape.
      if (live(w)) { w.work.turns++; visit(w, c, null); } // The shape's own binding names the control.
      return;
    default: throw Error('unknown event ' + kind);
  }
}

export function run(options, events) {
  const w = world(options);
  for (const event of events) apply(w, event);
  return w;
}

// What a person sees and what the app holds.
export function see(w) {
  const host = {};
  for (const c of all(w)) if (c.mounted) host[c.name] = c.host;
  return { host, slots: { ...w.slots } };
}
// What each reader was told, in order.
export const told = (w) => w.delivered.map((d) => [d.control, d.kind, d.value]);

// ---- The invariants a settled state can show (§5). Returns the sentences that are broken.
export function broken(w) {
  const out = [...w.broken];
  if (!live(w)) return out;
  for (const c of all(w)) {
    const queued = w.tasks.some((t) => t.name === c.name);
    if (!c.mounted) {
      if (c.pending || c.composing || c.owed || c.gesture || c.hold || queued) out.push(`C9 the removed ${c.name} keeps state`);
      continue;
    }
    if (plain(c)) continue;
    const b = bound(w, c);
    const draft = c.editable === true && !read(c); // A field its author made editable keeps its native draft.
    const excused = c.composing || c.hold || awaited(c) || queued || c.silent || !c.shown || c.gesture || c.stale || draft;
    if (!excused && c.host !== norm(c, b)) out.push(`C1 ${c.name} shows ${JSON.stringify(c.host)} and the app holds ${JSON.stringify(b)}`);
    if (c.shown && (c.published !== b || c.shape !== shape(c))) out.push(`C2 ${c.name}'s record ${JSON.stringify(c.published)} is not the bound ${JSON.stringify(b)}`);
    if (c.owed && !(c.composing || c.hold)) out.push(`C4 ${c.name} is owed a write with no composition to wait for`);
    if (!read(c) && !draft && c.shown && !c.silent && !c.stale && !c.hold && !queued && c.host !== norm(c, b)) out.push(`C5 ${c.name} has no reader and shows a value the app does not hold`);
    if (c.cold !== c.cold0) out.push(`C6 ${c.name}'s reset default changed`);
  }
  const seen = new Set();
  for (const d of w.delivered) {
    const id = `${d.control}:${d.kind}:${d.edit}`;
    if (seen.has(id)) out.push(`C8 ${d.control} received edit ${d.edit} twice on ${d.kind}`);
    seen.add(id);
  }
  return out;
}
