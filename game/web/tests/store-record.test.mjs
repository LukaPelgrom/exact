// A page's own record kept with its save: in the save's one write, handed back with the world
// it was kept with, bounded, and absent from the bytes of a page that keeps none.
import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { readFile } from 'node:fs/promises';
import { page } from '../store.mjs';

const config = { save: 'save', settings: 'settings' };
async function host(make = page) {
  const blobs = new Map(), writes = [], asked = [];
  let tick = 2, delay;
  const storage = {
    get: async name => blobs.get(name),
    async put(name, bytes) { writes.push(name); blobs.set(name, Uint8Array.from(bytes)); },
    drop: async name => blobs.delete(name), close() {}, status: {},
  };
  const launch = async () => {
    const keeper = await make({ KeyA: 'left' }, config, storage);
    const controls = keeper.controls({
      request: async () => { const save = Uint8Array.of(tick); asked.push(tick); if (delay) await delay; return save; },
      release() {}, stop() {},
    });
    return { keeper, record: keeper.stored?.resume?.page, ...controls };
  };
  return { launch, blobs, writes, asked, advance() { tick++; }, delay(value) { delay = value; } };
}

/** The bytes a keep with no record writes: the save's length, the save, then the resume record. */
const UNRECORDED = [1, 0, 0, 0, 2, ...new TextEncoder().encode('{"settings":{"keys":{"KeyA":"left"},"volumes":{}}}')];

async function unrecorded(make = page) {
  const h = await host(make), c = await h.launch();
  await c.keep();
  assert.deepEqual([...h.blobs.get('save')], UNRECORDED, 'a keep with no record writes the bytes it wrote');
  assert.equal((await h.launch()).record, undefined);
}

async function recorded(make = page) {
  const h = await host(make), c = await h.launch();
  await c.keep(undefined, { at: 5 });
  assert.deepEqual(h.writes, ['save'], 'the record is in the save\'s one write');
  let read = await h.launch();
  assert.deepEqual([[...read.keeper.stored.save], read.record], [[2], { at: 5 }], 'the record comes back with its world');
  // Two keeps in flight: each world is kept with its own record, the later last.
  const held = () => { let release; h.delay(new Promise(resolve => { release = resolve; })); return release; };
  const releaseFirst = held();
  const first = read.keep(undefined, { at: 6 });
  while (h.asked.length < 2) await null;
  h.advance();
  const second = read.keep(undefined, { at: 7 });
  const releaseSecond = held();
  releaseFirst(); await first;
  read = await h.launch();
  assert.deepEqual([[...read.keeper.stored.save], read.record], [[2], { at: 6 }], 'the first keep is kept with its own record');
  releaseSecond(); await second;
  read = await h.launch();
  assert.deepEqual([[...read.keeper.stored.save], read.record], [[3], { at: 7 }], 'the second keep is kept with its own record');
  // A setting written later keeps the world with its record.
  await read.volume('master', 500);
  assert.deepEqual((await h.launch()).record, { at: 7 }, 'a setting keeps the record of the world it keeps');
}

async function bounded(make = page) {
  const h = await host(make), c = await h.launch();
  await c.keep(undefined, { at: 1 });
  await assert.rejects(c.keep(undefined, { at: 2, pad: 'x'.repeat(256) }), /record over 256 characters/);
  assert.deepEqual((await h.launch()).record, { at: 1 }, 'a record refused writes nothing');
  await c.keep(undefined, { at: 3, pad: 'x'.repeat(256 - 21) });
  assert.deepEqual((await h.launch()).record?.at, 3, 'a record of 256 characters is kept');
}

async function unchanged(make = page) {
  const h = await host(make), c = await h.launch(), record = { at: 5 };
  let release; h.delay(new Promise(resolve => { release = resolve; }));
  const kept = c.keep(undefined, record);
  record.at = 6; // the caller changes its own object while the save is asked for
  release(); await kept; h.delay(undefined);
  assert.deepEqual((await h.launch()).record, { at: 5 }, 'a record is kept as it was when its keep was asked');
  record.at = 7; await c.volume('master', 500);
  assert.deepEqual((await h.launch()).record, { at: 5 }, 'a setting keeps the record as it was kept');
}

test('a record changed after its keep is asked stores what it was', () => unchanged());
test('a keep with no record writes the bytes it wrote, and hands back no record', () => unrecorded());
test('a page\'s record is kept in its save\'s one write and handed back with that world', () => recorded());
test('a page\'s record is at most 256 characters of JSON, and one over is refused before anything is written', () => bounded());

async function mutated(...edits) {
  let source = await readFile(new URL('../store.mjs', import.meta.url), 'utf8');
  for (const [before, after] of edits) {
    assert(source.includes(before), 'the seed changes the implementation');
    source = source.replace(before, after);
  }
  return new Function(source.replace(/^export (default )?/gm, '') + '; return page;')();
}

const RESUME = 'const resume = { settings: settings(), page };';
const KEEP = `keep: (name = config.save, record, text = JSON.stringify(record ?? null), page = record === undefined ? undefined : JSON.parse(text)) => enqueue(async () => { // the record as it is when asked: a later change to the caller's object stores nothing`;

test('seeded record kept in every save, empty or not, is refused', async () => {
  const make = await mutated([RESUME, 'const resume = { settings: settings(), page: page ?? null };']);
  await assert.rejects(unrecorded(make), /writes the bytes it wrote/);
});

test('seeded record taken when the keep is asked, not with the world it keeps, is refused', async () => {
  // The record of the latest keep asked is written with whichever world is written next.
  const make = await mutated(
    [KEEP, KEEP.replace('=> enqueue(async () => {', '=> (latest = page, enqueue(async () => {')],
    ["          await write({ save, resume }, settings(), name);\n        }),", "          await write({ save, resume: { ...resume, page: latest } }, settings(), name);\n        })),"],
    ['let tail = Promise.resolve();', 'let tail = Promise.resolve(), latest;']);
  await assert.rejects(recorded(make), /the first keep is kept with its own record/);
});

test('seeded record read when the save is written, not when the keep is asked, is refused', async () => {
  const make = await mutated([KEEP, 'keep: (name = config.save, record) => enqueue(async () => { const text = JSON.stringify(record ?? null), page = record;']);
  await assert.rejects(unchanged(make), /as it was when its keep was asked/);
});

test('seeded record unbounded is refused', async () => {
  const make = await mutated(['.length > 256)', '.length > 1e9)']);
  await assert.rejects(bounded(make), /Missing expected rejection/);
});
