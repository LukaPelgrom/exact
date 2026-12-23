// A Presentation follows a commit with a picture. Only development joins late timings by submission.
export function frameMeter(report) {
  let last, start, begin, end, count = 0;
  function observe(next) {
    if (!end || !next || next.tick < end.tick || next.now < end.now) begin = next;
    end = next;
  }
  const frames = MARKS ? new Map() : null;
  function reset(at) {
    if (MARKS) begin = end = at === undefined ? undefined : end;
    start = last = at;
    count = 0;
    frames?.clear();
  }
  function read(replies) {
    for (const { submission, body } of replies) {
      if (body.name !== 'Presentation') continue;
      const now = performance.now();
      if (last !== undefined) frames?.set(submission, { interval: now - last, passes: [] });
      if (start === undefined) start = now;
      else count++;
      last = now;
    }
    if (MARKS) for (const { submission, body } of replies) {
      if (body.name === 'PassTime') frames.get(submission)?.passes.push(body);
    }
    if (!count || last - start < 500) return;
    report({ frames: count, fps: count * 1000 / (last - start), ...(MARKS ? details() : {}) });
    reset(last);
  }
  function details() {
    const intervals = [], passes = {};
    let gpuFrames = 0, total = 0;
    for (const frame of frames.values()) {
      intervals.push(frame.interval);
      if (!frame.passes.length || frame.passes.some(p => p.nanos === null)) continue;
      gpuFrames++;
      for (const { pass, nanos } of frame.passes) {
        const ms = Number(nanos) / 1e6;
        passes[pass] = (passes[pass] ?? 0) + ms;
        total += ms;
      }
    }
    for (const pass in passes) passes[pass] /= gpuFrames;
    const spanMs = end && end.now - begin.now;
    const progress = spanMs ? { spanMs, ticks: Number(end.tick - begin.tick) } : null;
    return { progress, intervals, gpuFrames, gpuMs: gpuFrames ? total / gpuFrames : null, passes };
  }
  return MARKS ? { read, reset, observe } : { read, reset };
}
