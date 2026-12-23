import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'bun:test';
import { compile, gameWorker, turns } from './lifecycle-cases.mjs';
import { bundleJs, protocolOf } from '../build.mjs';
import { pageSeams } from '../pages.mjs';

const read = file => readFile('game/web/' + file, 'utf8');
const source = await read('worker.mjs'), host = await read('host.mjs'), refusalSource = await read('refusal.mjs');
const meter = await read('../dev/frames.mjs');
const table = JSON.parse(await read('messages.json'));
const messages = protocolOf(table, ['frames']);
const record = compile(await read('record.mjs'), { messages }, 'record');
const picture = submission => ({ submission, body: { name: 'Presentation' } });
const pass = (submission, pass, nanos) => ({ submission, body: { name: 'PassTime', pass, nanos } });

function page(frameRate) {
  const pair = { './host.mjs': host, './worker.mjs': source };
  pageSeams(pair, { keys: {}, startText: '{}', frameRate });
  return pair;
}

test('choosing the frame listener preserves game keys and start arguments', () => {
  for (const frameRate of [false, true]) {
    const pair = { './host.mjs': host, './worker.mjs': source };
    pageSeams(pair, { keys: { KeyF: 'FRAME_RATE' }, startText: "({ name: 'FRAME_RATE' })", frameRate });
    assert.match(pair['./host.mjs'], /KeyF: 'FRAME_RATE'/);
    assert.match(pair['./worker.mjs'], /name: 'FRAME_RATE'/);
  }
});

async function check(worker, development) {
  let now = 0, batch = [];
  const h = gameWorker(worker, { refusalSource, env: { MARKS: development, performance: { now: () => now, mark() {} } } });
  h.device.pending = () => batch.length > 0;
  h.device.poll = () => batch.splice(0);
  const reports = () => h.messages.filter(m => m.type === 'frameStats').map(m => record(m.type, m).value);
  const tick = async (at, ...replies) => { now = at; batch = replies; h.frame(); await turns(); };
  const request = async (type, value) => {
    const id = h.send(type, { value });
    await turns();
    assert.equal(h.reply(id)?.error, '');
  };
  await h.start();
  await tick(0, picture(1n));
  await tick(500, picture(2n));
  assert.deepEqual(reports(), []);
  await request('watchFrames', true);
  await tick(510, picture(3n));
  await tick(610, picture(4n));
  await tick(700, { body: { name: 'Committed' } });
  await tick(810, pass(4n, 0, 1000000n), pass(4n, 1, 2000000n), picture(5n));
  assert.deepEqual(reports(), []);
  await tick(1010, pass(5n, 0, null), picture(6n));
  assert.equal(reports().length, 1);
  const [sample] = reports();
  const rate = { frames: 3, fps: 6 };
  assert.deepEqual(sample, development ? {
    ...rate, progress: null, intervals: [100, 200, 200], passes: { 0: 1, 1: 2 }, gpuMs: 3, gpuFrames: 1,
  } : rate);
  await tick(1510, picture(7n), picture(8n));
  assert.equal(reports()[1].fps, 4, 'both pictures share the poll and the previous window endpoint');
  await request('suspend', true);
  await request('suspend', false);
  await tick(5000, picture(9n));
  assert.equal(reports().length, 2);
  await tick(5500, picture(10n));
  if (development) assert.equal(reports()[2].gpuMs, null);
  else assert.deepEqual(reports()[2], { frames: 1, fps: 2 });
  await request('watchFrames', false);
  await tick(6000, picture(11n));
  await tick(6500, picture(12n));
  assert.equal(reports().length, 3);
  await request('watchFrames', true);
  await tick(9000, picture(13n));
  await request('clock', 'held');
  await request('clock', 'live');
  await tick(10000, picture(14n));
  assert.equal(reports().length, 3);
  h.raw.destroy();
  await turns();
  assert.equal(h.recovered(), 1);
  await tick(15000, picture(15n));
  assert.equal(reports().length, 3);
  await tick(15500, picture(16n));
  assert.equal(reports()[3].fps, 2);
  await h.stop();
}

for (const development of [false, true]) {
  test(development ? 'development joins late GPU replies by submission' : 'delivery counts only worker pictures and sends only the rate', async () => {
    const worker = meter + page(true)['./worker.mjs'];
    await check(worker, development);
    const seeds = [["'Presentation'", "'Committed'"], ['meter?.reset()', 'undefined'], ['< 500', '< 250']];
    if (development) seeds.push(['1e6', '1e3']);
    for (const [from, to] of seeds) {
      const seeded = worker.replace(from, to);
      assert.notEqual(seeded, worker);
      await assert.rejects(check(seeded, development), assert.AssertionError);
    }
  });
}

test('subscribing to frame rates never enables development commands or timing collection', async () => {
  assert(!Object.hasOwn(messages, 'development'));
  for (const name of ['frameStats', 'watchFrames']) {
    assert(Object.hasOwn(messages, name));
    assert(!Object.hasOwn(protocolOf(table), name));
  }
  const { main } = await bundleJs('./frames.mjs', { './frames.mjs': meter });
  assert.match(main.code, /Presentation/);
  assert.doesNotMatch(main.code, /Map|PassTime|gpuMs|intervals|nanos|MARKS|progress|spanMs|observe/);
});

test('the host forwards samples only to an active listener on a page that opts in', async () => {
  for (const [development, enabled] of [[true, true], [false, true], [false, false]]) {
    let worker;
    const requests = [];
    class Worker {
      constructor() { worker = this; }
      postMessage(data) {
        requests.push(structuredClone(data));
        queueMicrotask(() => this.onmessage({ data: { type: 'reply', id: data.id, result: {}, error: '' } }));
      }
      terminate() {}
    }
    const env = {
      MARKS: development, BRIDGE: false, LOOKS: false, SOUND: false, GAMEPAD: false, ASSETS: false, EMBED: false,
      Worker, performance, navigator: {}, window: new EventTarget(), document: Object.assign(new EventTarget(), { querySelector: () => null }),
      record: (type, data) => ({ type, ...data }), devicePixelRatio: 1, matchMedia: () => new EventTarget(),
      ResizeObserver: class { observe() {} disconnect() {} },
    };
    const canvas = Object.assign(new EventTarget(), { getBoundingClientRect: () => ({ width: 100, height: 50 }), transferControlToOffscreen: () => ({}) });
    const game = await compile(page(enabled)['./host.mjs'], env, 'open')(canvas);
    if (enabled) {
      assert.throws(() => game.onFrame(true), /fix: pass a function or null/);
      const samples = [];
      const report = () => worker.onmessage({ data: record('frameStats', { value: { fps: 15 } }) });
      await game.onFrame(sample => samples.push(sample));
      report();
      await game.onFrame(null);
      report();
      assert.deepEqual(samples, [{ fps: 15 }]);
      assert.deepEqual(requests.filter(m => m.type === 'watchFrames').map(m => m.value), [true, false]);
    } else assert.equal(game.onFrame, undefined);
    await game.close();
  }
});

async function progress(worker) {
  let now = 0, next = 1n << 54n, batch = [], flags = 1;
  const h = gameWorker(worker, {
    refusalSource, nextTick: () => next,
    env: { MARKS: true, performance: { now: () => now, mark() {} } },
    wasm: (_, out) => ({ live() { const bytes = new Uint8Array(9); bytes[0] = flags; bytes[5] = 4; out(bytes); return 0; } }),
  });
  h.device.pending = () => batch.length > 0;
  h.device.poll = () => batch.splice(0);
  const turn = async (ms, ticks, bits, ...pictures) => {
    now = ms;
    next += BigInt(ticks);
    flags = bits;
    batch = pictures.map(picture);
    h.frame(ms);
    await turns();
  };
  const samples = () => h.messages.filter(m => m.type === 'frameStats').map(m => m.value.progress);
  await h.start();
  h.send('watchFrames', { value: true });
  await turns();
  await turn(0, 0, 0);
  await turn(10, 0, 1, 1n);
  await turn(60, 1, 0);
  await turn(510, 3, 1, 2n, 3n);
  assert.deepEqual(samples(), [{ spanMs: 510, ticks: 4 }]);
  await turn(1010, 0, 1, 4n);
  assert.deepEqual(samples()[1], { spanMs: 500, ticks: 0 });
  await turn(1020, 1, 2);
  h.send('input', { kind: { name: 'Pressed', 0: 'jump' } });
  await turns();
  await turn(2010, 0, 1, 5n);
  assert.equal(samples()[2], null);
  await turn(2510, 3, 1, 6n);
  assert.deepEqual(samples()[3], { spanMs: 500, ticks: 3 });
  await h.stop();
}

test('development measures live progress independently of pictures and admitted time', async () => {
  const worker = meter + page(true)['./worker.mjs'];
  await progress(worker);
  for (const [from, to] of [
    ['Number(end.tick - begin.tick)', 'count'],
    ['Number(end.tick - begin.tick)', 'Number(end.tick) - Number(begin.tick)'],
    ['turned.rest', 'false'],
    ['meter?.observe(', '(turned.draw || turned.rest) && meter?.observe('],
  ]) {
    const seeded = worker.replace(from, to);
    assert.notEqual(seeded, worker);
    await assert.rejects(progress(seeded), assert.AssertionError);
  }
});
