import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { frameSchema } from '../frame-schema.mjs';
import { encodeWire } from '../ring.mjs';
import { encodeFrame } from './frame-codec.mjs';
import { fixture, handle, implementation } from './upload-fixture.mjs';

// The refusal corpus the shared validator, the reference and Metal answer
// (`gpu/wgpu/tests/fixtures/refusals.rs`): a release ring, with no
// validator, refuses each malformed frame by the same name before any GPU
// call, its first write included, and its reader and preflight pass the
// frames the others accept.
globalThis.GPUTextureUsage = { COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, RENDER_ATTACHMENT: 16 };
const cases = (await readFile(new URL('./refusal-cases.hex', import.meta.url), 'utf8')).trim().split('\n').map(line => {
  const [refusal, name, hex] = line.split('\t');
  return { refusal, name, bytes: Uint8Array.from(hex.match(/../g), h => parseInt(h, 16)) };
});
const named = reason => String(reason).replace(/^Error: /, '').split(';')[0];

async function answers(api) {
  const s = await fixture(api);
  let calls = 0;
  for (const owner of [s.raw, s.raw.queue]) for (const key of Object.keys(owner)) {
    const f = owner[key];
    if (typeof f === 'function' && key !== 'pushErrorScope' && key !== 'popErrorScope') owner[key] = (...args) => { calls++; return f.apply(owner, args); };
  }
  const wrong = [];
  try {
    for (const [i, c] of cases.entries()) {
      if (c.refusal === 'accepted') {
        try { s.access.preflight(s.access.scan(c.bytes)); } catch (e) { wrong.push(`${c.name}: ${e}`); }
        continue;
      }
      const before = calls, id = BigInt(i + 1);
      s.device.submit_bytes(id, c.bytes);
      await s.microtasks();
      const reply = s.replies().find(r => r.submission === id);
      const reason = reply?.body.refusal?.reason;
      if (reply?.body.name !== 'Refused' || named(reason) !== c.refusal) wrong.push(`${c.name}: ${reply?.body.name} ${reason}`);
      if (calls !== before) wrong.push(`${c.name}: ${calls - before} GPU calls before the refusal`);
    }
  } finally { s.device.free(); }
  return wrong;
}

test('the ring refuses each malformed frame as the validator does', async () => {
  assert(cases.filter(c => c.refusal !== 'accepted').length >= 30, 'the corpus holds its refusals');
  assert.deepEqual(await answers(), []);
});
for (const [name, from, to] of [
  ['depth copies whole', "if(a.format.name==='Depth32Float'", "if(false&&a.format.name==='Depth32Float'"],
  ['constant reset a pass', 's.pass=true;s.constant=s.reads=false;', 's.pass=true;'],
]) test(`seed: ${name}`, async () => {
  const wrong = await answers(await implementation(`refusals-${name.replaceAll(' ', '-')}`, from, to));
  assert(wrong.length > 0, 'the seeded ring met every refusal');
});

// A reader built before tags 29 and 30 refuses a frame holding either as an
// unknown command, without naming it (LLP 1187 D2): a producer sends them only
// to a reader of this revision.
test('a reader without the blend constant and the copy refuses them as unknown', async () => {
  const reader = await readFile(new URL('../command-reader.mjs', import.meta.url), 'utf8');
  for (const tag of [29, 30]) assert.equal(reader.split(`commandReaders[${tag}]=`).length, 2, `one registration of tag ${tag}`);
  const built = new URL('../../target/upload-fixes/', import.meta.url);
  await mkdir(built, { recursive: true });
  await writeFile(new URL('old-command-reader.mjs', built), reader.replace(/commandReaders\[(29|30)\]=\w+;/g, ''));
  const api = await implementation('old-reader', "from './command-reader.mjs'", "from '../upload-fixes/old-command-reader.mjs'");
  const s = await fixture(api);
  try {
    const constant = cases.find(c => c.name === 'constant at its bounds'), copy = cases.find(c => c.name === 'copy of a region');
    for (const [i, c] of [constant, copy].entries()) {
      s.device.submit_bytes(BigInt(i + 1), c.bytes);
      await s.microtasks();
      const reply = s.replies().find(r => r.submission === BigInt(i + 1));
      assert.equal(reply.body.name, 'Refused');
      assert.equal(named(reply.body.refusal.reason), 'unknown wire tag', c.name);
    }
  } finally { s.device.free(); }
});

test('ring forwards CreateAnisotropicSampler maxAnisotropy and refuses invalid anisotropy before GPU calls', async () => {
  const s = await fixture();
  const seen = [];
  const orig = s.raw.createSampler?.bind(s.raw);
  s.raw.createSampler = desc => { seen.push(desc); return orig ? orig(desc) : {}; };
  const samplerFrame = (index, filter, mipmap, anisotropy) => encodeWire({
    commands: [{
      name: 'CreateAnisotropicSampler',
      handle: { index, generation: 1 },
      desc: {
        address: { name: 'Repeat' },
        mag: { name: filter },
        min: { name: filter },
        mipmap: { name: mipmap },
        compare: null,
      },
      anisotropy,
    }],
    bytes: new Uint8Array(),
  }, frameSchema, frameSchema.record);
  try {
    s.device.submit_bytes(1n, samplerFrame(0, 'Linear', 'Linear', 8));
    await s.microtasks();
    const ok = s.replies().find(r => r.submission === 1n);
    assert.equal(ok?.body.name, 'Committed');
    assert.equal(seen.length, 1);
    assert.equal(seen[0].maxAnisotropy, 8);

    const before = seen.length;
    for (const [sub, filter, mipmap, aniso, expectName] of [
      [2n, 'Linear', 'Linear', 0, 'sampler anisotropy'],
      [3n, 'Linear', 'Linear', 17, 'sampler anisotropy'],
      [4n, 'Nearest', 'Linear', 8, 'anisotropic filter'],
      [5n, 'Linear', 'Nearest', 8, 'anisotropic filter'],
    ]) {
      s.device.submit_bytes(sub, samplerFrame(Number(sub), filter, mipmap, aniso));
      await s.microtasks();
      const reply = s.replies().find(r => r.submission === sub);
      assert.equal(reply?.body.name, 'Refused', `sub ${sub}`);
      assert.equal(named(reply.body.refusal.reason), expectName, `sub ${sub}`);
    }
    assert.equal(seen.length, before, 'refused frames must make zero createSampler calls');
  } finally { s.device.free(); }
});

test('release RingDevice refuses reusing a retired handle index in the same generation', async () => {
  const s = await fixture();
  const make = (commands) => encodeWire({ commands, bytes: new Uint8Array() }, frameSchema, frameSchema.record);
  const createBuf = make([{
    name: 'CreateBuffer',
    handle: { index: 1, generation: 1 },
    desc: { size: 16n, usage: 1 },
  }]);
  const destroyBuf = make([{
    name: 'Destroy',
    kind: { name: 'Buffer' },
    handle: { index: 1, generation: 1 },
  }]);
  try {
    s.device.submit_bytes(1n, createBuf);
    await s.microtasks();
    assert.equal(s.replies().find(r => r.submission === 1n)?.body.name, 'Committed');

    s.device.submit_bytes(2n, destroyBuf);
    await s.microtasks();
    assert.equal(s.replies().find(r => r.submission === 2n)?.body.name, 'Committed');

    // Frame 3 attempts to recreate retired handle index 1 in generation 1: must be refused.
    s.device.submit_bytes(3n, createBuf);
    await s.microtasks();
    const reply3 = s.replies().find(r => r.submission === 3n);
    assert.equal(reply3?.body.name, 'Refused');
    assert(String(reply3.body.refusal.reason).includes('retired'), reply3.body.refusal.reason);
  } finally { s.device.free(); }
});

test('ReadTexture teardown guards #readback after close or rejection without unmap throw', async () => {
  const s = await fixture();
  let resolveMap, rejectMap;
  const origCreateBuffer = s.raw.createBuffer.bind(s.raw);
  const readbackBuffers = [];
  s.raw.createBuffer = (desc) => {
    const buf = origCreateBuffer(desc);
    if (desc.usage === 9) {
      readbackBuffers.push(buf);
      buf.mapAsync = () => new Promise((res, rej) => { resolveMap = res; rejectMap = rej; });
      buf.getMappedRange = () => new Uint8Array(desc.size).buffer;
      buf.unmap = () => { throw Error('already unmapped/destroyed'); };
      buf.destroy = () => {};
    }
    return buf;
  };
  s.raw.createTexture = (desc) => ({ desc, destroy() {}, createView() { return {}; } });
  s.raw.createCommandEncoder = () => ({
    copyTextureToBuffer() {},
    finish() { return []; },
  });
  const make = (commands) => encodeWire({ commands, bytes: new Uint8Array() }, frameSchema, frameSchema.record);
  const setupAndRead = (texIdx, into) => make([
    {
      name: 'CreateTexture',
      handle: { index: texIdx, generation: 1 },
      desc: {
        size: { width: 1, height: 1 },
        format: { name: 'Rgba8Unorm' },
        usage: 1, // COPY_SRC
        samples: { name: 'One' },
        layers: 0,
      },
    },
    { name: 'ReadTexture', texture: { index: texIdx, generation: 1 }, into },
  ]);

  let unhandled = null;
  const onUnhandled = (e) => { unhandled = e; };
  process.on('unhandledRejection', onUnhandled);
  try {
    // Case 1: mapAsync rejects while device is live -> Fault reply, no throw from unmap().
    s.device.submit_bytes(1n, setupAndRead(10, 1n));
    await s.microtasks();
    assert.equal(s.replies().find(r => r.submission === 1n)?.body.name, 'Committed');
    assert.equal(readbackBuffers.length, 1);
    rejectMap(Error('map failed'));
    await s.microtasks();
    await new Promise(r => setTimeout(r, 0));
    const replies1 = s.replies();
    assert(replies1.some(r => r.submission === 1n && r.body.name === 'Fault'), 'live mapAsync rejection emits Fault');

    // Case 2: device closed via free() before mapAsync fulfills -> no Readback reply, no unhandled rejection.
    s.device.submit_bytes(2n, setupAndRead(11, 2n));
    await s.microtasks();
    assert.equal(s.replies().find(r => r.submission === 2n)?.body.name, 'Committed');
    assert.equal(readbackBuffers.length, 2);
    s.device.free();
    resolveMap();
    await s.microtasks();
    await new Promise(r => setTimeout(r, 0));
    assert.equal(unhandled, null, `unexpected unhandledRejection: ${unhandled}`);
  } finally {
    process.off('unhandledRejection', onUnhandled);
    s.device.free();
  }
});

const texture = (width, height, layers = 0, format = 'Rgba8Unorm') => ({
  name: 'CreateTexture', handle,
  desc: { size: { width, height }, format: { name: format }, usage: 1, samples: { name: 'One' }, layers },
});
const mip = width => [{ ...texture(width, 1), name: 'CreateMipTexture', levels: 2 }];
const buffer = (size, usage) => [{ name: 'CreateBuffer', handle, desc: { size, usage } }];
const read = (...size) => [
  texture(...size),
  { name: 'ReadTexture', texture: handle, into: 1n },
  { name: 'Destroy', kind: { name: 'Texture' }, handle },
];
const past = (n, what, most, fix = `use at most ${most} ${what}`) => `Error: ${n} ${what} exceed the device limit of ${most}; fix: ${fix}`;
const pastRead = n => past(n, 'readback bytes (256-byte row alignment)', 1024, 'read a smaller texture');
const limited = [
  ['vertex buffer', buffer(1024n, 10), buffer(1025n, 10), past(1025, 'vertex buffer bytes', 1024)],
  ['index buffer', buffer(1024n, 6), buffer(1025n, 6), past(1025, 'index buffer bytes', 1024)],
  ['storage buffer', buffer(1024n, 34), buffer(1025n, 34), past(1025, 'storage buffer bytes', 1024)],
  ['vertex and index buffer', buffer(1024n, 14), buffer(1025n, 14), past(1025, 'vertex buffer bytes', 1024)],
  ['copy buffer', buffer(1024n, 3), buffer(1025n, 3), past(1025, 'buffer bytes', 1024)],
  ['largest buffer', buffer(1024n, 10), buffer(0xffffffffffffffffn, 10), past(0xffffffffffffffffn, 'vertex buffer bytes', 1024)],
  ['texture width', [texture(64, 1)], [texture(65, 1)], past(65, 'pixels per texture side', 64)],
  ['texture height', [texture(1, 64)], [texture(1, 65)], past(65, 'pixels per texture side', 64)],
  ['mip texture', mip(64), mip(65), past(65, 'pixels per texture side', 64)],
  ['texture layers', [texture(1, 1, 4)], [texture(1, 1, 5)], past(5, 'texture layers', 4)],
  ['readback', read(64, 4), read(1, 5), pastRead(1280)],
  ['wide readback', read(64, 2, 0, 'Rgba16Float'), read(33, 3, 0, 'Rgba16Float'), pastRead(1536)],
];

async function limits(api) {
  api ??= await implementation();
  for (const [name, fits, over, text] of limited) for (const direct of [false, true]) {
    const s = await fixture(api), label = `${name}, ${direct ? 'direct' : 'staged'}`;
    Object.assign(s.raw.limits, { maxBufferSize: 1024, maxTextureDimension2D: 64, maxTextureArrayLayers: 4 });
    let textures = 0;
    s.raw.createTexture = () => { textures++; return { destroy() {} }; };
    s.raw.createCommandEncoder = () => ({ copyTextureToBuffer() {}, finish: () => [] });
    async function submit(id, commands) {
      const bytes = encodeFrame({ commands, bytes: new Uint8Array() });
      if (direct) s.submit({ bytes, arenaLength: 0, staging: true }, id);
      else s.device.submit_bytes(id, bytes);
      await s.microtasks();
      return s.replies().find(r => r.submission === id)?.body;
    }
    try {
      const reply = await submit(1n, over);
      assert.equal(reply?.name, direct ? 'Fault' : 'Refused', label);
      const reason = direct ? reply.reason : reply.refusal.reason;
      const effects = '; frame may have run part-way; applied 0 write bytes and 0 command buffers; creations unpublished';
      assert.equal(reason, direct ? text + effects : text, label);
      assert.equal(s.counts().allocations, 0, label);
      // The direct reader can stage a texture before seeing the readback.
      if (!direct || over.length === 1) assert.equal(textures, 0, label);
      assert.equal((await submit(2n, fits))?.name, 'Committed', `${label} at the limit`);
      if (fits.length > 1) {
        assert.equal(s.buffers[0].size, 1024, label);
        await s.deliver();
        assert.equal(s.replies()[0]?.body.name, 'Readback', label);
      }
    } finally { s.device.free(); }
  }
}
test('a frame past a device limit is refused with its size and the limit', () => limits());
for (const [name, from, to] of [
  ['limit itself refused', 'if(n>most)fail', 'if(n>=most)fail'],
  ['height unread', 'side=Math.max(d.size.width,d.size.height)', 'side=d.size.width'],
  ['direct path unchecked', 'this.#preflightCommand(c,frame,overlay);', ''],
  ['row padding unread', 'rowPitch=bytes=>Math.ceil(bytes/256)*256', 'rowPitch=bytes=>bytes'],
  ['later destroy hides the readback size', 'overlay.get(kind)?.get(h.index)?.desc??this.#lookup(kind,h).desc', 'this.#lookup(kind,h,overlay).desc'],
]) test(`seed: ${name}`, async () => {
  const api = await implementation(`limits-${name.replaceAll(' ', '-')}`, from, to);
  await assert.rejects(limits(api), { code: 'ERR_ASSERTION' });
});
