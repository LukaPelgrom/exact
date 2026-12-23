import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'bun:test';
import { wireMode } from '../build.mjs';

const raw = await readFile('game/web/wire.mjs', 'utf8');
const source = raw.replaceAll('BRIDGE', 'true');
function load(source, View = DataView) {
  return new Function('DataView', source.replaceAll('export ', '') + '\nreturn { encode, decode, encodedSize };')(View);
}
const codec = load(source);
const message = { record: [['topic', 'Str'], ['payload', { seq: 'U8' }]] };
const input = { record: [['at', 'U64'], ['player', 'U8'], ['kind', { variants: [[5, 'Message', [['0', message]]]] }]] };
const event = payload => ({ at: 83n, player: 1, kind: { name: 'Message', 0: { topic: 'duo', payload } } });
const shapes = ['Bool', 'U8', 'U16', 'U32', 'U64', 'I8', 'I16', 'I32', 'I64', 'F32', 'F64', 'Str', { record: [['count', 'U32'], ['label', 'Str']] }, { variants: [[2, 'Count', [['value', 'U32']]]] }, { option: 'U32' }, { array: [2, 'U32'] }, { seq: 'U32' }, input];
const values = [true, 255, 65535, 123456, 99n, -128, -32768, -123456, -99n, 1.25, 1.5, '世界', { count: 7, label: 'score' }, { name: 'Count', value: 8 }, 9, [1, 2], [3, 4, 5], event([0, 128, 255])];
const fixtures = JSON.parse(await readFile('game/web/tests/fixtures/publication-wire.json', 'utf8'));
function canonical(encoder) {
  for (let i = 0; i < shapes.length; i++) {
    assert.deepEqual([...encoder(values[i], shapes[i])], fixtures[i], 'bytes match the Rust encoder');
    assert.deepEqual(codec.decode(Uint8Array.from(fixtures[i]), shapes[i]), values[i]);
  }
  assert.deepEqual([...encoder(null, { option: 'U32' })], fixtures.at(-1));
}
test('every kind agrees with canonical bytes written by Rust', () => canonical(codec.encode));
test('matching wrong endianness at both ends still fails the Rust fixture', () => {
  const badSource = source.replaceAll(', true)', ', false)');
  const bad = load(badSource);
  assert.equal(bad.decode(bad.encode(123456, 'U32'), 'U32'), 123456);
  assert.throws(() => canonical(bad.encode), /bytes match the Rust encoder/);
});
test('malformed values and bytes refuse before they cross', () => {
  assert.throws(() => codec.encode({ count: '7', label: 'score' }, shapes[12]));
  assert.throws(() => codec.decode(new Uint8Array([2]), 'Bool'));
  assert.throws(() => codec.decode(new Uint8Array([1, 0]), 'U8'));
  assert.throws(() => codec.decode(new Uint8Array([1]), 'U32'));
});

test('declared capacities and exact fields refuse before input', () => {
  for (const [value, shape] of [['éé', { str: 3 }], [[1, 2], { seq: 'U8', max: 1 }], [{ count: 1, label: 'x', extra: 0 }, shapes[12]], [1e100, 'F32'], ['', { seq: 'U8' }]]) assert.throws(() => codec.encode(value, shape));
  assert.equal(codec.decode(codec.encode('é', { str: 2 }), { str: 2 }), 'é');
});

test('a payload is measured against the remaining budget before encoding', () => {
  assert.equal(codec.encodedSize({ text: 'é' }, { record: [['text', { str: 3 }]] }, 6), 6);
  assert.throws(() => codec.encodedSize('éé', { str: 3 }, 65536), /capacity/);
  assert.throws(() => codec.encodedSize([1n, 2n], { seq: 'U64', max: 2 }, 19), /budget/);
  assert.throws(() => codec.encodedSize(Array(257).fill(0), { seq: 'U8', max: 256 }, 65536), /capacity/);
});

test('non-finite raw float payloads are refused at admission', () => {
  for (const [bytes, shape] of [[[0, 0, 192, 127], 'F32'], [[0, 0, 0, 0, 0, 0, 240, 127], 'F64']]) assert.throws(() => codec.decode(Uint8Array.from(bytes), shape), /finite/);
});

test('worker codec specialization preserves canonical encoding and strict reading', () => {
  const writer = load(wireMode(raw, false)), reader = load(wireMode(raw, true));
  assert.equal(writer.encode.length, 2);
  canonical(writer.encode);
  for (let i = 0; i < shapes.length; i++) assert.deepEqual(reader.decode(Uint8Array.from(fixtures[i]), shapes[i]), values[i]);
  assert.throws(() => reader.decode(Uint8Array.from([0, 0, 192, 127]), 'F32'), /finite/);
  assert.throws(() => reader.decode(Uint8Array.from(fixtures[11]), { str: 3 }), /capacity/);
});

function measured(source) {
  let views = 0;
  class Measured extends DataView {
    constructor(...args) {
      super(...args);
      views++;
    }
  }
  return { ...load(source, Measured), views: () => views };
}

function byteRun(source) {
  const page = measured(source);
  for (const n of [0, 23, 45, 8192]) {
    const shape = { seq: 'U8', max: n }, value = Array.from({ length: n }, (_, i) => i & 255);
    const before = page.views();
    const bytes = page.encode(value, shape);
    assert.equal(page.encodedSize(value, shape, n + 4), bytes.length);
    assert.deepEqual([...bytes], [n & 255, n >> 8, 0, 0, ...value]);
    assert.deepEqual(page.decode(bytes, shape), value);
    assert(page.views() - before <= 2, 'a view for each length, none per byte');
    assert.throws(() => page.decode(bytes.subarray(0, bytes.length - 1), shape), /truncated/);
  }
}
test('a byte sequence allocates views for its lengths alone', () => byteRun(source));
test('the byte check catches a return to per-element conversion', () => {
  assert.throws(() => byteRun(source.replaceAll("s.seq === 'U8'", "s.seq === 'never'")), /none per byte/);
});
test('the byte path preserves bounds and integer checks during sizing and encoding', () => {
  const shape = { seq: 'U8', max: 2 };
  for (const value of [NaN, -1, 256, 2.2, '1', 1n, undefined]) {
    assert.throws(() => codec.encode([0, value], shape), /invalid U8/);
    assert.throws(() => codec.encodedSize([0, value], shape, 100), /invalid U8/);
  }
  assert.throws(() => codec.decode(Uint8Array.from([3, 0, 0, 0, 0, 0, 0]), shape), /capacity/);
});

test('worker views are bounded by the five message headers', () => {
  const writer = measured(wireMode(raw, false)), reader = measured(wireMode(raw, true));
  for (const length of [23, 85, 8192]) {
    const value = event(Array.from({ length }, (_, i) => i & 255));
    const writes = writer.views(), reads = reader.views();
    const bytes = writer.encode(value, input);
    assert.deepEqual(bytes, codec.encode(value, input));
    assert.deepEqual(reader.decode(bytes, input), value);
    assert(writer.views() - writes <= 5, 'writing needs at most one view per header');
    assert(reader.views() - reads <= 5, 'reading needs at most one view per header');
  }
  assert.throws(() => writer.encode(event([256]), input), /invalid U8/);
  assert.throws(() => reader.decode(codec.encode(event([1]), input).subarray(0, -1), input), /truncated/);
});

test('sizing refuses an oversized byte sequence before reading its first element', () => {
  const bytes = Array(65533).fill(0);
  Object.defineProperty(bytes, 0, { get() { assert.fail('read a byte before checking the size'); } });
  assert.throws(() => codec.encodedSize(bytes, { seq: 'U8', max: bytes.length }, 65536), /payload budget/);
});

test('the capacity refusal tells the receiver to rebuild a mismatched page', () => {
  assert.throws(() => codec.decode(Uint8Array.of(3, 0, 0, 0), { seq: 'U8', max: 2 }), /fix: rebuild the page/);
});
