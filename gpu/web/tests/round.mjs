import { decodeReplies } from './replies.mjs';
import { loadReplyCorpus } from './reply-corpus.mjs';
const assert = (ok, why) => { if (!ok) throw Error(why); };
const tick = () => new Promise(requestAnimationFrame);
const wait = async (predicate, why) => {
  const end = performance.now() + 5000;
  while (!predicate()) { assert(performance.now() < end, why); await tick(); }
};
const canvas = (side = 256) => Object.assign(document.createElement('canvas'), { width: side, height: side });
async function checked() { const m = await import('./check/exact_gpu_web.js'); await m.default(); return m; }
async function drain(d, id, expectedRefusal) {
  const replies = [];
  await wait(() => { replies.push(...decodeReplies(d.poll())); return replies.some(r => r.id === BigInt(id) && [0, 6].includes(r.tag)); }, 'submission deadline');
  assert(!replies.some(r => r.tag === 1), 'unexpected fault');
  const refusal = replies.find(r => r.tag === 6);
  if (expectedRefusal) {
    assert(refusal?.id === BigInt(id) && expectedRefusal.test(refusal.reason), `expected ${expectedRefusal}, got ${refusal?.reason ?? 'commit'}`);
  } else {
    assert(!refusal, refusal?.reason);
  }
}
export async function recovery(seed) {
  const { WebDevice, fixture } = await checked(), d = await WebDevice.make(canvas());
  const generation = d.generation(), adapters = [d.adapter()];
  let reason;
  if (seed === 'live-recovery') d.recover = async () => {};
  try { await d.recover(); } catch (e) { reason = String(e); }
  assert(/not lost/.test(reason) && d.generation() === generation, 'live recovery must refuse without changing the session');
  d.submit(1n, fixture(1, 0, 0)); await drain(d, 1);
  d.destroy(); await wait(() => decodeReplies(d.poll()).some(r => r.tag === 5), 'loss deadline');
  d.failRecoveryOnce();
  if (seed === 'recovery-consumed') { const recover = d.recover.bind(d); d.recover = async () => { try { await recover(); } catch(e) { d.free(); throw e; } }; }
  try { await d.recover(); assert(false, 'forced recovery succeeded'); } catch (e) { assert(/forced recovery/.test(String(e)), 'failed recovery reason'); }
  assert(d.generation() === generation, 'failed recovery changed generation');

  await d.recover(); assert(d.generation() === generation + 1, 'same session retry');
  d.submit(2n, fixture(2, 0, 0)); await drain(d, 2);
  adapters.push(d.adapter());
  return { result: 'live refusal; failed recovery retried on the same object', adapters };
}
export async function worker(seed = '') {
  const { fixture } = await checked();
  const w = new Worker(`./worker-test.mjs?seed=${seed}`, { type: 'module' });
  const events = [], replies = [];
  w.onmessage = ({ data }) => { events.push(data); if (data.terminals) events.push(...data.terminals); if (data.replies) replies.push(...decodeReplies(data.replies)); };
  const send = (id, bytes) => w.postMessage({ id: BigInt(id), frame: bytes.buffer }, [bytes.buffer]);
  const terminals = () => events.filter(e => e.terminal);
  const until = (predicate, why) => wait(predicate, `${why}: ${JSON.stringify(events, (_, v) => typeof v === 'bigint' ? String(v) : v)}`);
  try {
    const c = canvas().transferControlToOffscreen();
    w.postMessage({ type: 'start', canvas: c }, [c]);
    send(1, fixture(1, 0, 0)); send(2, fixture(1, 6, 0)); send(3, fixture(1, 7, 0));
    w.postMessage({ type: 'start' });
    await until(() => terminals().length >= 3, 'early frames lost');
    assert(String(terminals().slice(0, 3).map(e => e.id)) === '1,2,3' && terminals().every(e => e.terminal === 'committed'), 'early frames commit in arrival order');
    assert(events.some(e => e.refused === 'start'), 'second start must be refused');
    await until(() => replies.filter(r => r.tag === 2).length === 3, 'readbacks must drain');
    const before = events.filter(e => e.replies).at(-1).pollsAtReply, idleMessages = events.length;
    for (let i = 0; i < 60; i++) await tick();
    assert(events.length === idleMessages, 'idle worker posted unsolicited messages');
    w.postMessage({ test: 'stats' }); await until(() => events.some(e => e.polls !== undefined), 'idle poll stats');
    assert(events.at(-1).polls === before, 'idle worker polled during 60 animation frames');
    w.postMessage({ type: 'recover' }); send(40, fixture(1, 1, 0));
    await until(() => terminals().length === 4, 'live recovery discarded a frame');
    assert(events.some(e => e.refused === 'recover' && e.state === 'ready') && terminals().at(-1).terminal === 'committed', 'live recovery changes worker state');
    w.postMessage({ test: 'destroy' }); await until(() => replies.some(r => r.tag === 5), 'worker loss');
    w.postMessage({ type: 'recover' }); send(4, fixture(2, 0, 0)); send(5, fixture(2, 1, 0));
    await until(() => terminals().length === 6, 'frames during recovery');
    assert(terminals().slice(4).every(e => e.terminal === 'committed'), 'recovery frames refused');
    w.postMessage({ test: 'pausePoll' }); send(6, fixture(2, 1, 0)); send(7, fixture(2, 1, 0)); w.postMessage({ test: 'throwPoll' });
    await until(() => terminals().length === 8, 'poll exception cancellation');
    assert(terminals().slice(6).every(e => e.terminal === 'cancelled'), 'poll failure must cancel outstanding ids');
    w.postMessage({ type: 'recover' }); send(8, fixture(2, 1, 0)); await until(() => terminals().length === 9, 'failed worker refusal');
    assert(terminals().at(-1).terminal === 'refused' && /recover|restart/.test(terminals().at(-1).reason), 'failed worker must name the fix');
    assert(events.filter(e => e.refused === 'recover').at(-1).state === 'failed', 'failed recovery must retain failed state');
    assert(events.filter(e => e.error).length === 1, 'failure reason must be reported once');
    w.postMessage({ type: 'stop' }); await until(() => events.some(e => e.stopped), 'stop acknowledgement');
    return { order: '1,2,3', recovery: '4,5', cancelled: '6,7', refused: '8', idleFrames: 60, idlePolls: 0, adapters: events.filter(e => e.ready).map(e => e.adapter) };
  } finally { w.terminate(); }
}
export async function postingAndStop() {
  const { fixture } = await checked(), outcomes = [];
  for (const operation of ['throwPost', 'stop']) {
    const w = new Worker('./worker-test.mjs', {type:'module'}), events = [];
    w.onmessage = ({data}) => { events.push(data); events.push(...data.terminals ?? []); };
    try {
      const c = canvas().transferControlToOffscreen(); w.postMessage({type:'start', canvas:c}, [c]);
      await wait(() => events.some(e => e.ready), 'failure fixture startup');
      w.postMessage({test:'pausePoll'});
      for (const id of [1,2]) { const bytes = fixture(1, id === 1 ? 0 : 1, 0); w.postMessage({id:BigInt(id),frame:bytes.buffer},[bytes.buffer]); }
      if (operation === 'stop') w.postMessage({type:'stop'}); else w.postMessage({test:operation});
      await wait(() => events.filter(e => e.terminal).length === 2, `${operation} failed to cancel`);
      assert(events.filter(e => e.terminal).every(e => e.terminal === 'cancelled'), `${operation} cancellations`);
      if (operation === 'throwPost') {
        const bytes = fixture(1,1,0); w.postMessage({id:3n,frame:bytes.buffer},[bytes.buffer]);
        await wait(() => events.filter(e => e.terminal).length === 3, 'post failure later refusal');
        assert(events.filter(e => e.terminal).at(-1).terminal === 'refused' && events.filter(e => e.error).length === 1, 'post failure must report once and refuse later frames');
      } else await wait(() => events.some(e => e.stopped), 'stop did not close');
      outcomes.push({operation, adapters:events.filter(e => e.ready).map(e => e.adapter)});
    } finally { w.terminate(); }
  }
  return outcomes;
}
export async function workerSurfaces() {
  const { fixtureSurface } = await checked(), w = new Worker('./worker-test.mjs', {type:'module'}), events = [], replies = [];
  w.onmessage = ({data}) => { events.push(data); events.push(...data.terminals ?? []); if(data.replies) replies.push(...decodeReplies(data.replies)); };
  try {
    w.postMessage({type:'start'});
    for (const [surface,side] of [[1,256],[2,128]]) { const c=canvas(side).transferControlToOffscreen(); w.postMessage({type:'attach',surface,canvas:c},[c]); }
    await wait(() => events.filter(e => e.done === 'attach').length === 2, 'worker attachments');
    const submit = (id,surface,side,slot) => { const f=fixtureSurface(1,surface,side,slot); w.postMessage({id:BigInt(id),frame:f.buffer},[f.buffer]); };
    submit(1,1,256,1); submit(2,2,128,2);
    await wait(() => replies.filter(r => r.tag===2).length === 2, 'worker surface readbacks');
    for (const r of replies.filter(r => r.tag===2)) {
      const counts=[0,0,0]; for(let i=0;i<r.bytes.length;i+=4) counts[r.bytes[i]?1:r.bytes[i+1]?2:0]++;
      assert(String(counts) === String([52736,9600,3200].map(n => n*(r.width/256)**2)), 'worker surface pixels');
    }
    w.postMessage({type:'resize',surface:1,width:128,height:128});
    await wait(() => events.some(e => e.done==='resize'), 'worker resize'); submit(3,1,128,3);
    await wait(() => replies.some(r => r.id===3n && r.tag===2 && r.width===128), 'worker resized pixels');
    w.postMessage({type:'detach',surface:2}); await wait(() => events.some(e => e.done==='detach'), 'worker detach'); submit(4,2,128,4);
    await wait(() => events.some(e => e.id===4n && e.terminal==='refused'), 'worker detached refusal');
    assert(events.some(e => e.id===4n && /surface 2.*attach/.test(e.reason)), 'worker detached surface name');
    return {result:'attach, resize and detach messages reach one device', adapters:events.filter(e => e.ready).map(e => e.adapter)};
  } finally { w.terminate(); }
}
export async function surfaces(seed) {
  const { WebDevice, fixtureSurface } = await checked(), d = await WebDevice.make();
  const adapters = [d.adapter()];
  const a = canvas(), b = canvas(128); a.id = 'surface1'; b.id = 'surface2'; document.body.append(a, b);
  await d.attach(1, a); await d.attach(2, b);
  for (const [id, side] of [[1, 256], [2, 128]]) { d.submit(BigInt(id), fixtureSurface(1, id, side, id)); await drain(d, id); }
  if (window.snapshotSurfaces) await window.snapshotSurfaces('attached', [256, 128]);
  const smaller = fixtureSurface(1, 1, 128, 3);
  d.submit(3n, smaller);
  await drain(d, 3, /^cannot copy texture to canvas; fix: present a canvas-sized RGBA8 texture with COPY_SRC$/);
  if (seed === 'resize-ignored') d.resize = async () => {};
  await d.resize(1, 128, 128); d.submit(4n, smaller); await drain(d, 4);
  if (window.snapshotSurfaces) await window.snapshotSurfaces('resized', [128, 128]);
  if (seed === 'detach-ignored') d.detach = () => {};
  await d.detach(2); d.submit(5n, fixtureSurface(1, 2, 128, 4));
  await drain(d, 5, /surface 2.*attach/i);
  await d.attach(2, b); d.destroy(); await wait(() => decodeReplies(d.poll()).some(r => r.tag === 5), 'surface loss');
  d.failRecoveryOnce();
  if (seed === 'lost-attachments') { const recover = d.recover.bind(d); d.recover = async () => { await recover(); d.detach(1); }; }
  try { await d.recover(); assert(false, 'forced surface recovery succeeded'); } catch(e) { assert(/forced recovery/.test(String(e)), 'surface recovery refusal'); }
  assert(d.generation() === 1, 'failed configuration changed the session');
  await d.recover();

  for (const id of [1, 2]) { d.submit(BigInt(id + 5), fixtureSurface(2, id, 128, id)); await drain(d, id + 5); }
  if (window.snapshotSurfaces) await window.snapshotSurfaces('recovered', [128, 128]);
  adapters.push(d.adapter());
  return {result:'Two canvases recovered. The mismatched frame committed only after resize. The detached surface refused presentation.', adapters};
}
export async function measurement() {
  const { WebDevice, fixture } = await checked(), d = await WebDevice.make(canvas());
  const adapter = d.adapter(); assert(typeof adapter.isFallbackAdapter === 'boolean', 'creating adapter fallback flag missing');
  d.submit(1n, fixture(1, 2, 0)); await drain(d, 1);
  const written = [];
  for (const excess of [false, true]) {
    d.seedExcessUpload(excess);
    for (const k of [64, 65536]) {
      const before = d.uploaded(); d.submit(BigInt(k), fixture(1, 3, k)); await drain(d, k);
      const count = Number(d.uploaded() - before); written.push({ k, count, excess });
      assert(excess ? count > k : count === k, 'counter must observe uploads made inside the belt');
    }
  }
  return { adapter, written };
}
export async function schema() {
  const response = await fetch('./reply-schema.mjs'); assert(response.ok, 'generated reply schema missing');
  const corpus = await loadReplyCorpus();
  const replies = decodeReplies(corpus); assert(replies.length > 9, 'corpus must derive from Reply::examples');
  return { cases: replies.length };
}
window.roundChecks = async (only, seed = '') => {
  const results = {}, failures = [];
  for (const [name, check] of Object.entries({ recovery, worker, postingAndStop, workerSurfaces, surfaces, measurement, schema })) {
    if (only && only !== name) continue;
    try { results[name] = await check(seed); } catch (e) { failures.push(`${name}: ${e}`); }
  }
  if (failures.length) throw Error(failures.join('\n'));
  return results;
};
