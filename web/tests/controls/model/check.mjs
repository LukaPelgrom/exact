// Checks of the web control session's model (LLP 1172.011.000 §8): `bun web/tests/controls/model/check.mjs`.
//
// Every sequence holds its stated result under the decided rule and under each other answer it
// names, the invariants hold after each event of every sequence and of seeded random walks of ten
// to twenty events, and each named part of the rule, switched off, is refused by a named check.
// The model's platform half replays each recorded observation of a real control (`platform.mjs`)
// and gives the notifications and the value the browser gave.
// `bun web/tests/controls/model/emitted.mjs` runs the same events through the published page.
import { world, apply, see, told, broken, bound, rules, RULE } from './session.mjs';
import { sequences } from './sequences.mjs';
import { recorded } from './platform.mjs';
import { WALK, random, step } from './walks.mjs';

// A plan pays for a part only when one of its controls needs it (LLP 1172.011.000 §7). `needs` is
// what one control brings, from its own facts and whether any turn can run; a page ships the
// union. A control: `{ kind, bound, constant, moves, on: [...], form }`; `moves` is a place in the page that can change.
const TEXT = (c) => (c.kind ?? 'text') === 'text';
const reads = (c) => (c.on ?? []).some((e) => e === 'input' || e === 'change');
const chooses = (c) => c.bound === true || c.kind === 'select' && c.moves === true || (c.on ?? []).some((e) => ['input', 'change', 'press'].includes(e));
// A page links the writer when one of its controls writes: a reader, a bound text field where a turn can run, or a
// bound, handled or moving discrete control (`chooses`). An unread bound text field is readonly only there, or in a window, which
// rebuilds its rows (the markup's own decision).
export const controlled = (plan) => plan.controls.some((c) => TEXT(c) ? reads(c) || (c.bound === true && plan.turns) : chooses(c));
export function needs(c, turns, writes = controlled({ controls: [c], turns })) {
  const on = new Set(c.on ?? []), reader = on.has('input') || on.has('change'), bound = c.bound === true;
  // The platform's alone (§7). A text field with no value and a handler is managed only where the page links the writer.
  if (!(TEXT(c) ? bound || reader || on.size && !c.constant && writes : chooses(c))) return [];
  const out = [];
  if (bound && turns) out.push('writer');                   // the record and moment 1
  if (on.size) out.push('settle');                          // moment 2
  if (TEXT(c) && turns && (reader || bound && c.editable)) out.push('composition');
  if (TEXT(c) && turns && reader) out.push('hold');
  if (reader) out.push('early');                            // activation's read
  if (bound && !reader && !c.editable && (!TEXT(c) || writes || c.windowed)) out.push(TEXT(c) ? 'readonly' : 'unread'); // D5: markup, or the one delegated listener
  if (on.has('change')) out.push('offer');                  // the offered value and the edit number
  if (!TEXT(c) && c.kind !== 'checkbox' && on.has('change')) out.push('cancel');
  if (c.form && bound) out.push('reset');                   // D6
  return out;
}
export const selects = (plan) => [...new Set(plan.controls.flatMap((c) => needs(c, plan.turns, controlled(plan))))].sort();
const selections = [
  ['a page with no control ships nothing', { controls: [], turns: true }, []],
  ['a constant control with no handler ships nothing', { controls: [{ constant: true }, { kind: 'checkbox', constant: true }], turns: true }, []],
  ['a key handler on a constant field adds no control work beside a bound field', { controls: [{ constant: true, on: ['key'] }, { bound: true }], turns: true }, ['readonly', 'writer']],
  ['a key handler on a constant checkbox adds no control work beside a bound field', { controls: [{ kind: 'checkbox', constant: true, on: ['key'] }, { bound: true }], turns: true }, ['readonly', 'writer']],
  ['a press handler on a constant checkbox settles it', { controls: [{ kind: 'checkbox', constant: true, on: ['press'] }], turns: true }, ['settle']],
  ['a page whose every edit an input reader takes keeps no offer', { controls: [{ bound: true, on: ['input'] }, { kind: 'checkbox', bound: true, on: ['input'] }], turns: true }, ['composition', 'early', 'hold', 'settle', 'writer']],
  ['a bound field on a route with no local turn ships no writer and stays editable', { controls: [{ bound: true }], turns: false }, []],
  ['an unread bound field in a window stays readonly with no turn', { controls: [{ bound: true, windowed: true }], turns: false }, ['readonly']],
  ['an unread bound field beside a bound checkbox is readonly with no turn', { controls: [{ bound: true }, { kind: 'checkbox', bound: true }], turns: false }, ['readonly', 'unread']],
  ['a select only an input reader reads carries no cancellation', { controls: [{ kind: 'select', bound: true, on: ['input'] }], turns: true }, ['early', 'settle', 'writer']],
  ['an input-only select beside a change-only text field carries no cancellation', { controls: [{ kind: 'select', bound: true, on: ['input'] }, { bound: true, on: ['change'] }], turns: true }, ['composition', 'early', 'hold', 'offer', 'settle', 'writer']],
  ['an unread bound checkbox selects the one delegated listener', { controls: [{ kind: 'checkbox', bound: true }], turns: true }, ['unread', 'writer']],
  ['a change-only range selects cancellation and the offer', { controls: [{ kind: 'range', bound: true, on: ['change'] }], turns: true }, ['cancel', 'early', 'offer', 'settle', 'writer']],
  ['a form with a bound control selects the reset listener', { controls: [{ bound: true, on: ['input'], form: 'f' }], turns: true }, ['composition', 'early', 'hold', 'reset', 'settle', 'writer']],
];

let failures = 0, ran = 0;
const fail = (name, message) => { failures++; console.error(`FAIL ${name}\n     ${message}`); };
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// Runs a sequence and returns what it states, or throws at the first broken invariant. `steps`
// is what is true after each event: the values, and for each handler how many accepted turns it
// has run and the last payload it took.
export function outcome(sequence, words, lawful = true) {
  const w = world({ ...sequence.world, rules: words, touch: sequence.events.some(([kind]) => kind === 'cancel') }), steps = [];
  let before = { ...w.work };
  for (const event of sequence.events) {
    before = { ...w.work };
    apply(w, event);
    const law = lawful && broken(w)[0];
    if (law) throw Error(`after ${JSON.stringify(event)}: ${law}`);
    const ran = {};
    for (const r of w.ran) if (r.accepted) ran[`${r.control}.${r.kind}`] = { n: (ran[`${r.control}.${r.kind}`]?.n ?? 0) + 1, ...(r.kind === 'input' || r.kind === 'change' ? { v: r.value } : {}) };
    steps.push({ ...see(w), ran, touches: w.work.reads + w.work.writes - before.reads - before.writes });
  }
  const s = see(w), work = {};
  for (const k of ['reads', 'writes', 'visits']) work[k] = w.work[k] - before[k];
  return { host: s.host, slots: s.slots, told: told(w), work, turns: w.work.turns, steps, w };
}
// The first stated key the outcome does not hold, as text.
export function unmet(expected, actual) {
  for (const [key, value] of Object.entries(expected)) {
    if (key === 'told' || key === 'turns') { if (!same(actual[key], value)) return `${key} is ${JSON.stringify(actual[key])}, stated ${JSON.stringify(value)}`; continue; }
    if (key === 'host' && !Object.keys(value).length && Object.keys(actual.host).length) return `host is ${JSON.stringify(actual.host)}, stated none`;
    for (const [k, v] of Object.entries(value)) if (!same(actual[key][k], v)) return `${key}.${k} is ${JSON.stringify(actual[key][k])}, stated ${JSON.stringify(v)}`;
  }
  return null;
}

if (import.meta.main) {
  const rawWalks = process.env.EXACT_CONTROL_MODEL_WALKS;
  if (rawWalks !== undefined && (!rawWalks.trim() || !Number.isSafeInteger(Number(rawWalks)) || Number(rawWalks) < 1)) {
    throw new RangeError(`EXACT_CONTROL_MODEL_WALKS must be a positive integer, got ${JSON.stringify(rawWalks)}`);
  }
  const WALKS = rawWalks === undefined ? 20000 : Number(rawWalks);
  const ids = new Set();
  for (const q of sequences) {
    if (ids.has(q.id)) fail(q.id, 'the id names two sequences');
    ids.add(q.id);
    if (q.main !== 'same' && !q.differs) fail(q.id, 'main differs and the sequence does not say why');
    ran++;
    try {
      const miss = unmet(q.model, outcome(q, RULE));
      if (miss) fail(`${q.id} [rule] ${q.name}`, miss);
    } catch (error) { fail(`${q.id} [rule] ${q.name}`, error.message); }
    for (const [word, expected] of Object.entries(q.words ?? {})) {
      ran++;
      const [key, value] = word.split('=');
      if (!(key in RULE)) { fail(q.id, `no rule word ${key}`); continue; }
      try {
        // Another answer may break an invariant: that is what the alternative changes.
        const miss = unmet(expected, outcome(q, rules({ [key]: value }), false));
        if (miss) fail(`${q.id} [${word}] ${q.name}`, miss);
        else if (!unmet(expected, outcome(q, RULE, false))) fail(`${q.id} [${word}]`, 'the other answer states nothing the rule does not');
      } catch (error) { fail(`${q.id} [${word}] ${q.name}`, error.message); }
    }
  }
  for (const [name, plan, expected] of selections) {
    ran++;
    const got = selects(plan);
    if (!same(got, expected)) fail(name, `selects ${JSON.stringify(got)}`);
  }

  // ---- The platform half against what a real control did. No page is active: the world stays cold.
  const platform = recorded();
  for (const o of platform.observed) {
    ran++;
    if (o.failed) { fail(`platform ${o.id}`, `the observation did not run: ${o.failed}`); continue; }
    const w = world(o.world);
    for (const event of o.events) apply(w, event);
    const sent = o.sent.filter(([kind]) => kind === 'input' || kind === 'change').map(([kind, value]) => [kind, String(value)]);
    const gave = w.sent.map(([, kind, value]) => [kind, String(value)]);
    if (!same(gave, sent)) fail(`platform ${o.id}: ${o.says}`, `the model sends ${JSON.stringify(gave)}, the browser sent ${JSON.stringify(sent)}`);
    else if (String(w.controls.c.host) !== String(o.value)) fail(`platform ${o.id}: ${o.says}`, `the model leaves ${JSON.stringify(w.controls.c.host)}, the browser left ${JSON.stringify(o.value)}`);
  }

  // ---- Seeded random walks: the invariants hold after every event, and a turn's work is bounded
  // by the controls whose bound value or shape it changed.
  // Walks one seed under a rule set; returns the first broken sentence, or null.
  function walk(seed, words) {
    const next = random(seed), w = world({ ...WALK, rules: words }), events = [];
    const length = 10 + next(11), early = next(4);
    for (let i = 0; i < length; i++) {
      const event = i === early ? ['activate'] : step(next, i < early);
      events.push(event);
      const turnLike = ['turn', 'timer', 'reply'].includes(event[0]) && w.phase === 'active';
      const before = { ...w.work };
      // The controls this turn's changed slots name, and those among them whose bound value it changes.
      let named = 0, changed = 0;
      if (turnLike && event[1] !== 'refuse') {
        const slots = Object.keys(event[1]).filter((slot) => w.slots[slot] !== event[1][slot]), probe = { slots: { ...w.slots, ...event[1] } };
        for (const c of new Set(slots.flatMap((slot) => w.edges[slot] ?? []))) if (c.mounted && c.shown) { named++; if (bound(probe, c) !== c.published) changed++; }
      }
      apply(w, event);
      const law = broken(w)[0];
      if (law) return { events, law };
      if (turnLike) {
        const d = (k) => w.work[k] - before[k];
        if (d('reads')) return { events, law: `C3 a turn read ${d('reads')} controls` };
        if (d('visits') > named || d('writes') > changed) return { events, law: `C12 a turn that named ${named} controls and changed ${changed} visited ${d('visits')} and wrote ${d('writes')}` };
      }
    }
    return null;
  }
  let walked = 0;
  for (let seed = 0; seed < WALKS; seed++) {
    walked++;
    const found = walk(seed, RULE);
    if (found) { fail(`walk ${seed}`, `${found.law}\n     ${JSON.stringify(found.events)}`); if (failures > 12) break; }
  }

  // ---- Seeded faults: each part of the rule, switched off, is refused by a sequence or a walk.
  const faults = [
    ['settleRefused', false, 'the end of a refused turn'], ['compare', 'live', 'the comparison with the published value'], ['postpone', false, 'the wait for a composition'],
    ['token', false, 'the edit a cancellation belongs to'], ['readFirst', false, 'activation\'s read before any delivery'], ['defaults', 'published', 'the reset default'],
    ['edges', false, 'the binding edges: a turn that looks at every control', 'walk'],
  ];
  let seeded = 0;
  for (const [word, value, part, must] of faults) {
    const faulty = rules({ [word]: value });
    let caught = null, walked = null;
    for (const q of sequences) {
      try { if (unmet(q.model, outcome(q, faulty))) { caught = q.id; break; } } catch { caught = q.id; break; }
    }
    // The scan must be refused by the walk's own count of a turn's visits, not only by a sequence.
    for (let seed = 0; (!caught || must === 'walk') && !walked && seed < 2000; seed++) if (walk(seed, faulty)) walked = `walk ${seed}`;
    if (must === 'walk' ? walked && caught : caught ?? walked) seeded++; else fail(`seeded fault: ${part}`, must === 'walk' ? 'a sequence and a walk must both refuse it' : 'no sequence and no walk refuses it');
  }

  const byMain = { same: 0, defect: 0, decision: 0, intended: 0 };
  for (const q of sequences) byMain[q.main === 'same' ? 'same' : q.differs.split(' ')[0]]++;
  console.info(JSON.stringify({
    sequences: sequences.length, runs: ran, selections: selections.length, walks: walked, faults: `${seeded}/${faults.length}`,
    platform: `${platform.observed.length} observed, ${platform.unobserved.length} not`, main: byMain, driven: sequences.filter((q) => !q.emitted).length, failures,
  }));
  process.exit(failures ? 1 : 0);
}
