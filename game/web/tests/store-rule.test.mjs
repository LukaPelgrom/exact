import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { readFile } from 'node:fs/promises';
import { pack, page, refusal } from '../store.mjs';

const config = { save: 'save', settings: 'settings' };
async function host(make = page, named = config) {
  const blobs = new Map(), writes = [], requests = [], aside = new Map();
  let tick = 2, delay, failure, quota = Infinity;
  const storage = {
    get: async name => blobs.get(name),
    async put(name, bytes) { if (failure) { const error = failure; failure = null; throw error; } writes.push(name); blobs.set(name, Uint8Array.from(bytes)); },
    drop: async name => blobs.delete(name), close() {}, status: {},
    // The store's own place for refused saves, as `open` keeps it: one row a save's name and identity, added and never put over.
    refused: async save => [...aside.values()].find(kept => kept.save === save) ?? null,
    async putRefused(save, identity, bytes) {
      const key = JSON.stringify([save, identity]);
      if (aside.has(key)) throw Error('ConstraintError');
      if (bytes.length > quota) throw refusal('quota', bytes.length);
      writes.push('refused'); aside.set(key, { save, identity, bytes: Uint8Array.from(bytes) });
    },
    dropRefused: async save => { for (const [key, kept] of aside) if (kept.save === save) aside.delete(key); },
  };
  const launch = async () => {
    const keeper = await make({ KeyA: 'left' }, named, storage);
    const controls = keeper.controls({
      request: async () => {
        requests.push(tick);
        const save = Uint8Array.of(tick);
        if (delay) await delay;
        return save;
      },
      release() {}, stop() {},
    });
    return { keeper, ...controls };
  };
  return { launch, blobs, aside, writes, requests, fail() { failure = Error('write refused'); }, quota(n) { quota = n; }, advance() { tick++; }, delay(value) { delay = value; } };
}

async function keptSettings(make = page) {
  const h = await host(make), c = await h.launch();
  await c.keep(); h.advance();
  await c.rebind({ KeyD: 'right' }); await c.volume('master', 725);
  const read = await h.launch();
  assert.deepEqual([...read.keeper.stored.save], [2], 'settings preserve the kept world');
  assert.deepEqual(read.settings(), { keys: { KeyD: 'right' }, volumes: { master: 725 } });
  assert.deepEqual(h.requests, [2], 'settings never request a world capture');
}

test('keep, advance, both settings changes, reload keeps the original world', () => keptSettings());

async function forgotten(make = page) {
  const h = await host(make), c = await h.launch();
  await c.volume('master', 425); await c.keep();
  await c.forget();
  let read = await h.launch();
  assert.equal(read.keeper.stored, null, 'forget removes the kept world');
  assert.equal(read.settings().volumes.master, 425, 'forget preserves settings');
  await c.volume('master', 725);
  read = await h.launch();
  assert.equal(read.keeper.stored, null, 'settings cannot restore a forgotten world');
  assert.equal(read.settings().volumes.master, 725);
}

test('keep, forget, volume, reload retains settings and a fresh world', () => forgotten());
// A save of another identity, as the session refuses it: the magic, the version, then the logic and content words.
const foreign = (logic, content = 7n) => {
  const save = new Uint8Array(32); save.set(new TextEncoder().encode('EXACT3GS')); const view = new DataView(save.buffer);
  view.setUint32(8, 3, true); view.setBigUint64(12, logic, true); view.setBigUint64(20, content, true);
  return pack(save, { settings: { keys: { KeyA: 'left' }, volumes: {} } });
};
const same = (a, b) => a && a.length === b.length && a.every((byte, i) => byte === b[i]);
// The page host's call at a load refusal, as `pages.mjs` writes it, and what it reported.
async function refuse(h, named = config) {
  const reported = [], c = await h.launch(); await c.keeper.reject(sentence => reported.push(sentence));
  return { c, reported, named };
}

async function keptAside(make = page, named = config) {
  const h = await host(make, named), first = foreign(0x11n);
  h.blobs.set(named.save, first);
  const { c, reported } = await refuse(h, named);
  assert.deepEqual(reported, [], 'a kept refusal reports nothing more');
  assert.equal(h.blobs.get(named.save).length < first.length, true, 'a fresh world takes the refused save\'s place');
  let kept = await c.refused();
  assert(same(kept?.bytes, first), 'the kept copy is the refused bytes');
  assert.deepEqual([kept.save, kept.identity], [named.save, { logic: '0x0000000000000011', content: '0x0000000000000007' }], 'the copy names its save and the identity it was written under');
  await c.forget(); await c.keep();
  kept = await (await h.launch()).refused();
  assert(same(kept?.bytes, first), 'a reset and a keep leave the kept copy');
  await c.forgetRefused();
  assert.equal(await c.refused(), null, 'forgetRefused removes it');
}
test('a refused save is kept aside with its identity; a reset leaves it and forgetRefused removes it', () => keptAside());
test("an author's save named as the old side key keeps its refused copy", () => keptAside(page, { save: 'refused-save', settings: 'settings' }));

async function holds(h, refused, reported, c, why) {
  assert.equal(reported.length, 1, `the storage's refusal is reported: ${reported}`);
  assert.match(reported[0], why);
  assert.match(reported[0], /stays where it is.*reset permanently discards this save.*fix: .*reload.*reset/, 'the sentence says what holds, what reset destroys and what to do');
  assert(same(h.blobs.get('save'), refused), 'the refused save stays where it is');
  await assert.rejects(c.keep(), /stays where it is/, 'a keep is refused');
  await assert.rejects(c.volume('master', 5), /stays where it is/, 'a setting is not written over it');
  assert(same(h.blobs.get('save'), refused), 'nothing is written over it');
  await c.forget(); await c.keep();
  assert.deepEqual([...h.blobs.get('save').subarray(4, 5)], [2], 'a reset turns keeping back on');
}
async function laterRefusal(make = page) {
  const h = await host(make), first = foreign(0x11n), later = foreign(0x22n);
  h.blobs.set('save', first); await refuse(h);
  h.blobs.set('save', later);
  const { c, reported } = await refuse(h);
  assert(same((await c.refused()).bytes, first), 'the earlier copy is kept');
  await holds(h, later, reported, c, /one is kept already/);
  assert(same((await c.refused()).bytes, first), 'the reset leaves the earlier copy');
}
test('a later refusal never replaces the kept copy and holds its place until a reset', () => laterRefusal());
test('a copy the storage refuses writes nothing and holds the save in its place until a reset', async () => {
  const h = await host(), refused = foreign(0x11n);
  h.blobs.set('save', refused); h.quota(refused.length - 1);
  const { c, reported } = await refuse(h);
  assert.equal(await c.refused(), null);
  await holds(h, refused, reported, c, /E0742: storage quota refused/);
});

// Seeds: each the old behaviour, refused by the check it names.
test('seeded copy under an author\'s name is refused', async () => {
  const make = await mutated(['await storage.putRefused(config.save, identityOf(stored.save), storedBlob);', "await storage.put('refused-save', storedBlob);"]);
  await assert.rejects(keptAside(make, { save: 'refused-save', settings: 'settings' }), /the kept copy is the refused bytes/);
});
test('seeded reset that removes the copy is refused', async () => {
  const make = await mutated(['const forget = () => enqueue(() => write(null, settings(), config.save, true));', 'const forget = () => enqueue(async () => { await write(null, settings(), config.save, true); await storage.dropRefused(config.save); });']);
  await assert.rejects(keptAside(make), /a reset and a keep leave the kept copy/);
});
test('seeded later refusal that replaces the copy is refused', async () => {
  const make = await mutated(["if (await storage.refused(config.save)) throw Error('one is kept already');", 'await storage.dropRefused(config.save);']);
  await assert.rejects(laterRefusal(make), /the earlier copy is kept/);
});
test('seeded discard when the copy fails is refused', async () => {
  const make = await mutated(['await storage.putRefused(config.save, identityOf(stored.save), storedBlob);', 'await storage.putRefused(config.save, identityOf(stored.save), storedBlob).catch(() => {});']);
  const h = await host(make), refused = foreign(0x11n);
  h.blobs.set('save', refused); h.quota(refused.length - 1);
  const { c, reported } = await refuse(h);
  await assert.rejects(holds(h, refused, reported, c, /E0742/), /the storage's refusal is reported/);
});
test('seeded keep that writes over the held save is refused', async () => {
  const make = await mutated(['if (holding && !reset) throw Error(holding);', '']);
  const h = await host(make), refused = foreign(0x11n);
  h.blobs.set('save', refused); h.quota(refused.length - 1);
  const { c, reported } = await refuse(h);
  await assert.rejects(holds(h, refused, reported, c, /E0742/), /a keep is refused/);
});
test('settings with no keep reopen with a fresh world', async () => {
  const h = await host(), c = await h.launch(); h.advance();
  await c.rebind({ KeyD: 'right' }); await c.volume('master', 725);
  const read = await h.launch();
  assert.equal(read.keeper.stored, null);
  assert.deepEqual(read.settings(), { keys: { KeyD: 'right' }, volumes: { master: 725 } });
  assert.deepEqual(h.requests, []);
});

async function flight(make = page) {
  const h = await host(make), c = await h.launch();
  let finish;
  h.delay(new Promise(resolve => { finish = resolve; }));
  const keep = c.keep();
  await Promise.resolve(); await Promise.resolve();
  let acknowledged = false;
  const volume = c.volume('master', 725).then(() => { acknowledged = true; });
  for (let i = 0; i < 10; i++) await Promise.resolve();
  const early = acknowledged;
  finish(); await Promise.all([keep, volume]);
  const read = await h.launch();
  assert.equal(read.settings().volumes.master, 725, 'a delayed keep cannot lose an acknowledged setting');
  assert.equal(early, false, 'a setting waits for the earlier keep to finish');
  assert.deepEqual([...read.keeper.stored.save], [2]);
}

test('a volume asked during a delayed keep commits after it', () => flight());
test('two keeps and a setting asked in one turn commit in that order', async () => {
  const h = await host(), c = await h.launch();
  await Promise.all([c.keep(), c.keep(), c.volume('master', 725)]);
  const read = await h.launch();
  assert.deepEqual(h.writes, ['save', 'save', 'save']);
  assert.deepEqual(h.requests, [2, 2]);
  assert.deepEqual([...read.keeper.stored.save], [2]);
  assert.equal(read.settings().volumes.master, 725);
});

for (const operation of ['keep', 'volume', 'rebind', 'forget']) {
  test(`a refused ${operation} preserves committed state and the queue remains usable`, async () => {
    const h = await host(), c = await h.launch();
    await c.keep(); h.advance(); h.fail();
    const failed = operation === 'volume' ? c.volume('master', 425)
      : operation === 'rebind' ? c.rebind({ KeyD: 'right' }) : c[operation]();
    const next = c.volume('master', 725);
    await assert.rejects(failed, /write refused/); await next;
    const read = await h.launch();
    assert.deepEqual([...read.keeper.stored.save], [2]);
    assert.deepEqual(read.settings(), { keys: { KeyA: 'left' }, volumes: { master: 725 } });
    await c.forget();
    assert.equal((await h.launch()).keeper.stored, null);
  });
}

test('a refused capture leaves the queue usable', async () => {
  const h = await host(), c = await h.launch();
  h.delay(Promise.reject(Error('capture refused')));
  const keep = c.keep(), setting = c.volume('master', 725);
  await assert.rejects(keep, /capture refused/); await setting;
  assert.equal((await h.launch()).keeper.stored, null);
  h.delay(null); await c.keep();
  assert.equal((await h.launch()).settings().volumes.master, 725);
});

async function mutated(...edits) {
  let source = await readFile(new URL('../store.mjs', import.meta.url), 'utf8');
  for (const [before, after] of edits) {
    assert(source.includes(before), 'the seed changes the implementation');
    source = source.replace(before, after);
  }
  return new Function(source.replace(/^export (default )?/gm, '') + '; return page;')();
}

test('seeded settings capturing the current world are refused', async () => {
  const make = await mutated(['await write(stored, next);',
    "await write({ save: Uint8Array.from(await request('save')), resume: { settings: settings() } }, next);"]);
  await assert.rejects(keptSettings(make), /settings preserve the kept world/);
});

test('seeded keep committing stale settings after a newer setting is refused', async () => {
  const make = await mutated(
    ['const done = tail.then(operation);', 'const done = Promise.resolve().then(operation);'],
    ['await write({ save, resume }, settings(), name);', 'await write({ save, resume }, resume.settings, name);']);
  await assert.rejects(flight(make), /delayed keep cannot lose an acknowledged setting/);
});

test('seeded forget retaining the cached world is refused', async () => {
  const make = await mutated(['if (name === config.save) { stored = world; holding = null; }', 'if (name === config.save) { if (world) stored = world; holding = null; }']);
  await assert.rejects(forgotten(make), /settings cannot restore a forgotten world/);
});
