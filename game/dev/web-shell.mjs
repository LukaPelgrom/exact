// Development-only browser shell for whole-instance game reload
// (LLP 1183.009 O6, O8, O11, O12, O14, O15; LLP 1229 D4 Slice 3).
// Stacks each generation's presentation <canvas> over the author's <canvas> from generation 0
// onward so transferControlToOffscreen() is never called on the author's <canvas>.

const WARM_BUDGET_MS = 10_000;
const HOLD_BUDGET_MS = 2_000;

/** Thin RPC client over one `web-worker.mjs` instance with timeout enforcement. */
export function createWorkerClient(workerUrl) {
  const worker = new Worker(workerUrl, { type: 'module' });
  let seq = 0;
  const pending = new Map();
  let onFailure, onPublish;

  worker.onmessage = ({ data }) => {
    if (data?.type === 'published') return onPublish?.(data);
    if (data?.type === 'failure') return onFailure?.(data.error);
    const entry = pending.get(data.id);
    if (!entry) return;
    pending.delete(data.id);
    clearTimeout(entry.timer);
    if (data.ok) entry.resolve(data.result);
    else entry.reject(new Error(data.error || 'worker call failed'));
  };
  const rejectPending = message => {
    for (const entry of pending.values()) {
      clearTimeout(entry.timer);
      entry.reject(new Error(message));
    }
    pending.clear();
  };
  worker.onerror = ev => {
    const message = ev?.message || 'worker crashed';
    rejectPending(message);
    onFailure?.(message);
  };

  const call = (op, payload = {}, { timeoutMs = 5_000, transfer = [] } = {}) =>
    new Promise((resolve, reject) => {
      const id = ++seq;
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`${op} timed out after ${timeoutMs} ms`));
      }, timeoutMs);
      pending.set(id, { resolve, reject, timer });
      worker.postMessage({ id, op, payload }, transfer);
    });

  return {
    call,
    listen(fail, publish) {
      onFailure = fail;
      onPublish = publish;
    },
    terminate() {
      rejectPending('worker terminated');
      worker.terminate();
    },
  };
}

/**
 * Pure input-queue reconciler for keys pressed/released during the O8 hold window (`O12`, Law 6):
 * a key pressed and released inside the hold gives neither event; a key still down stays held.
 */
export function compactHoldQueue(events) {
  const out = [];
  const pressedAt = new Map();
  for (const ev of events) {
    const action = ev.kind[0];
    if (ev.kind.name === 'Pressed') {
      pressedAt.set(action, out.length);
      out.push(ev);
    } else if (ev.kind.name === 'Released' && pressedAt.has(action)) {
      out[pressedAt.get(action)] = null;
      pressedAt.delete(action);
    } else {
      out.push(ev);
    }
  }
  return out.filter(Boolean);
}

// EventSource acknowledges receipt before a worker warms. Deduplicate inside the
// queue so a reconnect retries a failed swap even if the first attempt is still running.
export function createReloadQueue() {
  let serial = Promise.resolve();
  let applied;
  return (fn, eventId) => {
    const next = serial.then(async () => {
      if (eventId && eventId === applied) return;
      const result = await fn();
      if (eventId && result.ok) applied = eventId;
      return result;
    });
    serial = next.catch(() => {});
    return next;
  };
}

/** Stacks presentation canvases over the author's canvas, which keeps focus and input. */
export function mountReloadShell(authorCanvas, options, { keyMap, defaultArgs }, bind, publish) {
  // The shared focus-out check requires a DOM container.
  if (options.keyTarget === window) options = { ...options, keyTarget: document };
  const ready = Promise.withResolvers();
  // Keep percentages and parent selectors on the original canvas. Only the
  // presentation surface is out of flow.
  const anchor = CSS.supports('width: anchor-size(width)') && `--game-${crypto.randomUUID()}`;
  const previousAnchor = authorCanvas.style.anchorName;
  if (anchor) {
    const names = getComputedStyle(authorCanvas).anchorName;
    authorCanvas.style.anchorName = names === 'none' ? anchor : `${names}, ${anchor}`;
  }

  const statusBar = document.createElement('div');
  statusBar.dataset.exactReloadStatus = 'true';
  statusBar.style.font = '12px ui-monospace, SFMono-Regular, Menlo, monospace';
  statusBar.style.padding = '6px 8px';
  statusBar.style.whiteSpace = 'pre-wrap';
  statusBar.style.opacity = '0.85';
  authorCanvas.after(statusBar);

  let lastStatus = '';
  const setStatus = text => {
    lastStatus = text;
    statusBar.textContent = text;
  };

  let active = null;
  const documentPage = document.querySelector('meta[name="exact-page"]')?.content;
  let kept = null; // { genInfo, carried }
  let hold;
  let closed = false;
  const heldCodes = new Set();
  const contacts = new Map();
  const buttons = new Set();
  const events = [];
  const enqueue = createReloadQueue();

  const record = ev => {
    events.push(ev);
    return ev;
  };

  const stillHeldActions = () => {
    const actions = new Set(buttons);
    for (const code of heldCodes) actions.add(keyMap[code]);
    return Array.from(actions, action => ({ player: 0, action }));
  };

  const failure = error => {
    if (closed) return;
    setStatus(String(error));
    options.onError?.(String(error));
  };
  const request = async (op, payload) => {
    if (closed) throw new Error('session closed; fix: open a new game');
    if (hold) hold.events.push(payload);
    else if (active) await active.client.call(op, payload);
  };
  const send = kind => request('input', { kind, at: performance.now() });
  const action = (name, down) => {
    if (closed) return Promise.reject(new Error('session closed; fix: open a new game'));
    if (!down && !buttons.has(name)) return Promise.resolve();
    if (!active.actions?.includes(name)) throw new Error(`unknown action ${name}; fix: declare the action in the schema`);
    if (buttons.has(name) === down) return Promise.resolve();
    if (down) buttons.add(name);
    else buttons.delete(name);
    if ([...heldCodes].some(code => keyMap[code] === name)) return Promise.resolve();
    return send({ name: down ? 'Pressed' : 'Released', 0: name });
  };
  const handle = {
    state: async () => {
      if (closed) throw new Error('session closed; fix: open a new game');
      return active.client.call('state');
    },
    press: name => action(name, true),
    release: name => action(name, false),
    close: () => shell.close(),
  };
  const scale = () => Math.min(devicePixelRatio || 1, options.maxPixelRatio ?? Infinity) * (options.renderScale ?? 1);
  // Sample again on completion so a slow surface skips intermediate sizes.
  function resized() {
    const view = active;
    if (!view || hold || view.resizing) return;
    const { width, height } = authorCanvas.getBoundingClientRect();
    if (!anchor) {
      Object.assign(view.canvas.style, {
        left: `${authorCanvas.offsetLeft}px`, top: `${authorCanvas.offsetTop}px`,
        width: `${width}px`, height: `${height}px`,
      });
    }
    const size = { width, height, scale: scale() };
    if (!width || !height || JSON.stringify(size) === JSON.stringify(view.size)) return;
    view.size = size;
    view.resizing = true;
    view.client.call('resize', size).catch(view.report).finally(() => {
      view.resizing = false;
      if (active === view) resized();
    });
  }
  const resize = new ResizeObserver(resized);
  resize.observe(authorCanvas);
  function resumeInput(swapped) {
    const queued = hold;
    hold = null;
    resized();
    if (!queued) return;
    // Adoption already cancelled the saved contact. Keep only a new stroke
    // that began inside the hold. On refusal the old worker still owns both.
    let cancelled = swapped && queued.contact;
    for (const event of compactHoldQueue(queued.events)) {
      if (cancelled && event.kind.name === 'Pointer') {
        const phase = event.kind[0].phase.name;
        if (phase === 'Move') continue;
        cancelled = false;
        if (phase !== 'Down') continue;
      }
      request('input', event).catch(failure);
    }
    if (cancelled) {
      for (const id of contacts.keys()) {
        if (authorCanvas.hasPointerCapture(id)) authorCanvas.releasePointerCapture(id);
      }
      contacts.clear();
    }
  }

  function watchInput(bridge) {
    const controller = new AbortController();
    const listen = (target, type, handler) =>
      target.addEventListener(type, handler, { signal: controller.signal });
    function ratioChanged() {
      const query = matchMedia(`(resolution: ${devicePixelRatio}dppx)`);
      query.addEventListener('change', ratioChanged, { once: true, signal: controller.signal });
      resized();
    }
    ratioChanged();
    if (!anchor) listen(window, 'resize', resized);
    bind({
      canvas: authorCanvas, options, keys: keyMap, BRIDGE: bridge,
      held: heldCodes, contacts, buttons, listen, request, failure,
    });
    return controller;
  }

  let bridge = !!options.keyTarget;
  let listeners = watchInput(bridge);
  function show(genInfo, { client, canvas, warmed }) {
    const next = !!(warmed.actions || options.keyTarget);
    if (bridge !== next) {
      listeners.abort();
      listeners = watchInput(next);
      bridge = next;
    }
    // Retire a removed button as a physical release. A key alias may have
    // changed while the old button still suppressed its edges.
    for (const name of buttons) if (!warmed.actions?.includes(name)) action(name, false);
    const old = active;
    const report = error => {
      if (active?.client === client) failure(error);
    };
    active = { gen: genInfo.gen, genInfo, client, canvas, actions: warmed.actions, report };
    const onPublish = (name, value) => {
      if (active?.client === client) options.onPublish(name, value);
    };
    const read = () => client.call('read').catch(report);
    client.listen(report, data => {
      if (active?.client !== client) return;
      try {
        publish(warmed.shapes, { onPublish }, data, report);
      } catch (error) {
        report(error);
      } finally {
        if (active?.client === client) read();
      }
    });
    if (warmed.shapes) read();
    canvas.style.visibility = 'visible';
    if (old) {
      old.canvas.remove();
      old.client.call('end').catch(() => {}).finally(() => old.client.terminate());
    } else {
      // Startup may span a failed build. Only live holds cross the first draw.
      for (const { action } of stillHeldActions()) send({ name: 'Pressed', 0: action }).catch(failure);
      for (const pointer of contacts.values()) {
        send({ name: 'Pointer', 0: { ...pointer, phase: { name: 'Down' } } }).catch(failure);
      }
    }
    ready.resolve(handle);
    resumeInput(true);
  }

  authorCanvas.tabIndex = authorCanvas.tabIndex < 0 ? 0 : authorCanvas.tabIndex;

  async function warmCandidate(genInfo) {
    const { gen, wasmUrl, schemaUrl } = genInfo;
    const canvas = document.createElement('canvas');
    canvas.dataset.exactReloadGen = String(gen);
    Object.assign(canvas.style, {
      all: 'initial', position: 'absolute', pointerEvents: 'none', visibility: 'hidden',
      zIndex: getComputedStyle(authorCanvas).zIndex,
    });
    if (anchor) {
      canvas.style.positionAnchor = anchor;
      canvas.style.inset = 'anchor(top) auto auto anchor(left)';
      canvas.style.width = 'anchor-size(width)';
      canvas.style.height = 'anchor-size(height)';
    }
    authorCanvas.after(canvas);
    const offscreen = canvas.transferControlToOffscreen();
    const client = createWorkerClient('/dev/web-worker.mjs');
    const rect = authorCanvas.getBoundingClientRect();
    const config = {
      gen, wasmUrl, schemaUrl, canvas: offscreen, observe: !!options.onPublish,
      defaultArgs: genInfo.defaultArgs ?? defaultArgs,
      width: rect.width || authorCanvas.width || 640,
      height: rect.height || authorCanvas.height || 360,
      scale: scale(),
    };
    try {
      const warmed = await client.call('warm', config, { timeoutMs: WARM_BUDGET_MS, transfer: [offscreen] });
      return { ok: true, canvas, client, warmed };
    } catch (err) {
      client.terminate();
      canvas.remove();
      return { ok: false, error: err.message };
    }
  }

  function takeHandoff() {
    if (!history.state?.__exactPageReload) return;
    const { __exactPageReload: handoff, ...fields } = history.state;
    const incoming = window.navigation?.currentEntry.getState();
    const entry = incoming === undefined ? handoff.entry : incoming;
    history.replaceState(Object.keys(fields).length ? fields : handoff.state, '');
    if (entry !== undefined) navigation.updateCurrentEntry({ state: entry });
    return handoff;
  }

  // Generation changes, rollback and restart share one hold and one handoff.
  // Back uses the kept save. Restart keeps the current save but starts at zero.
  async function applyGenerationNow(genInfo, command = 'reload', fromServer = false) {
    if (closed) return record({ ok: false, outcome: 'refused', error: 'shell closed' });
    if (!genInfo) {
      const error = command === 'back' ? 'no kept generation' : 'no active generation';
      return record({ ok: false, outcome: 'refused', error });
    }
    const old = active;
    // An empty marker is a preview awaiting its first snapshot. A custom host can omit the marker.
    const page = documentPage || old?.genInfo.pageDigest;
    const refresh = (old || documentPage !== undefined) && genInfo.pageDigest !== page;
    if (refresh && !fromServer) {
      return record({ ok: false, outcome: 'refused', error: 'different page files' });
    }
    // A first failure belongs on the loading page. A failed edit leaves the
    // working page alone and reports only in the editor.
    const report = old ? setStatus : failure;
    const { gen } = genInfo;
    if (command === 'reload' && genInfo.digest && old?.genInfo.digest === genInfo.digest) {
      setStatus(`gen ${old.gen} kept (inputs unchanged)`);
      return { ok: true, gen: old.gen, outcome: 'unchanged' };
    }
    const started = performance.now();
    const cand = await warmCandidate(genInfo);
    if (!cand.ok) {
      const stage = command === 'reload' ? 'warm' : command + '-warm';
      if (!closed) report(`gen ${gen} abandoned (warm): ${cand.error}`);
      return record({ ok: false, gen, stage, error: cand.error });
    }
    const { canvas, client, warmed } = cand;
    const budget = { timeoutMs: HOLD_BUDGET_MS };
    const rewind = command === 'back';
    const levels = stillHeldActions();
    const holdStart = performance.now();
    try {
      if (closed) throw new Error('shell closed');
      let carried;
      if (old) {
        hold = { events: [], contact: contacts.size !== 0 };
        if (!rewind) await old.client.call('hold', {}, budget);
        carried = rewind ? kept.carried : await old.client.call('carry', {}, budget);
      } else if (genInfo.pageDigest && !refresh) {
        // The page can change again during navigation. Only the worker judges save compatibility.
        const handoff = takeHandoff();
        if (handoff && handoff.session === genInfo.session) kept = handoff.kept;
        carried = kept?.carried;
      }
      let result;
      if (!carried || command === 'restart') {
        const initial = await client.call('start', {}, budget);
        result = { ...initial, outcome: old ? 'restarted' : 'started' };
      } else {
        const { save, argsBytes, seed } = carried;
        const adopted = await client.call('adopt', {
          save, argsBytes, seed,
          allowRestart: !rewind && genInfo.allowRestart !== false,
          stillHeld: levels,
        }, budget);
        const drawn = await client.call('draw', {}, budget);
        if (!rewind && performance.now() - holdStart > HOLD_BUDGET_MS) {
          throw new Error(`hold exceeded ${HOLD_BUDGET_MS} ms budget`);
        }
        await client.call('show', {}, budget);
        result = { ...adopted, ...drawn };
        if (rewind) result.outcome = 'rolled-back';
      }
      if (closed) throw new Error('shell closed');
      if (refresh) {
        // Validate the worker, but keep the old game running if the author cancels navigation.
        client.terminate();
        canvas.remove();
        if (old) {
          const fields = history.state?.constructor === Object ? history.state : {};
          const state = fields === history.state ? {} : history.state;
          const entry = window.navigation?.currentEntry.getState();
          const next = { session: genInfo.session, kept: { genInfo: old.genInfo, carried }, state, entry };
          history.replaceState({ ...fields, __exactPageReload: next }, '');
        }
        // Keep later builds queued during navigation. The new document receives the latest.
        if (window.navigation) await navigation.reload().finished.catch(takeHandoff);
        else location.reload();
        if (old) {
          old.client.call('resume', {}, budget).catch(failure);
          resumeInput(false);
        }
        return record({ ok: true, gen, outcome: 'refreshing' });
      }
      show(genInfo, cand);
      if (old && !rewind) kept = { genInfo: old.genInfo, carried };
      const holdMs = Math.round(performance.now() - holdStart);
      const elapsed = old ? `hold ${holdMs}` : Math.round(performance.now() - started);
      const why = result.refusal || (result.paused && 'paused: no tick ran');
      const label = why ? `${result.outcome} (${why})` : result.outcome;
      setStatus(`gen ${gen} ${label} at tick ${result.tick} (${elapsed} ms)`);
      return record({ ok: true, gen, ...result, surface: warmed.surface, holdMs });
    } catch (err) {
      client.terminate();
      canvas.remove();
      if (old && !closed) {
        if (!rewind) await old.client.call('resume', {}, budget).catch(failure);
        resumeInput(false);
      }
      const stage = command === 'reload' ? (old ? 'adopt' : 'start') : command;
      if (!closed) report(`gen ${gen} abandoned (${stage}): ${err.message}${old ? ' (kept gen ' + old.gen + ')' : ''}`);
      return record({ ok: false, gen, stage, error: err.message });
    }
  }

  const sse = new EventSource('/dev/reload/stream');
  const onGeneration = ev => enqueue(() => applyGenerationNow(JSON.parse(ev.data), 'reload', true), ev.lastEventId);
  const onDiagnostic = ev => enqueue(() => {
    if (!closed) statusBar.textContent = JSON.parse(ev.data).message ?? lastStatus;
  });
  sse.addEventListener('generation', onGeneration);
  sse.addEventListener('diagnostic', onDiagnostic);

  const shell = {
    get canvas() { return closed ? null : authorCanvas; },
    ready: ready.promise,
    applyGeneration: genInfo => enqueue(() => applyGenerationNow(genInfo)),
    back: () => enqueue(() => applyGenerationNow(kept?.genInfo, 'back')),
    restart: () => enqueue(() => applyGenerationNow(active?.genInfo, 'restart')),
    events,
    status: () => (!closed && active ? active.client.call('status') : Promise.resolve(null)),
    activeGen: () => (closed ? null : (active?.gen ?? null)),
    close() {
      if (closed) return;
      closed = true;
      hold = null;
      heldCodes.clear();
      buttons.clear();
      contacts.clear();
      resize.disconnect();
      listeners.abort();
      ready.reject(new Error('session closed; fix: open a new game'));
      sse.removeEventListener('generation', onGeneration);
      sse.removeEventListener('diagnostic', onDiagnostic);
      sse.close();
      active?.client?.terminate();
      active?.canvas?.remove();
      active = null;
      statusBar.remove();
      if (anchor) authorCanvas.style.anchorName = previousAnchor;
    },
  };
  return shell;
}
