// Web Contract UI <-> exact3 World Bridge (LLP 1183.011, LLP 1225.003, LLP 1241 D2).
// Connects `exact-static-web` (`canvas surface=world()`, `exactSurface("world")`,
// `postMessage(cmd, "world")`) directly to `game/web/embed.mjs` (`mount`) with
// pass-through single-source Rust `hud_json` and per-mount lifecycle tokens.

export const MAX_PENDING_POSTS = 64;

/** Extracts the single-source Rust Contract HUD JSON string from an
 *  `embed.mjs` publication record (`{ hud_json: "..." }`), or raw JSON string,
 *  without duplicating the simulation projection. */
export function extractHudJson(record) {
  if (typeof record === 'string') return record;
  if (!record || typeof record !== 'object') return null;
  if (typeof record.hud_json === 'string') return record.hud_json;
  return null;
}

/** Attaches a `game/web/embed.mjs` world mount function to the static web
 *  runtime's `exact.gpu` + `exact.surfaceRecord` boundary with isolated per-mount
 *  tokens, queues, and close-once lifecycle guarantees (LLP 1225.003 D3). */
export function attachWorldBridge({
  mount,
  name = 'world',
  exact = (globalThis.exact ??= {}),
  options = {},
  extract = extractHudJson,
} = {}) {
  if (typeof mount !== 'function') {
    throw new TypeError('attachWorldBridge requires a mount(canvas, options) function');
  }

  let nextToken = 0;
  let active = null;
  let hasMountedOnce = false;
  let readyPromise = Promise.resolve(false);
  // Boot-time posts received before the first mount attaches; never reused across mounts.
  const preMountQueue = [];

  const closeHandleOnce = (state) => {
    if (!state || state.handleClosed || !state.handle) return;
    state.handleClosed = true;
    state.handle.close?.();
  };

  const detachActive = () => {
    const old = active;
    if (!old) return;
    active = null;
    if (!old.closed) {
      old.closed = true;
      old.ready = false;
      old.queue.length = 0;
      closeHandleOnce(old);
    }
    exact.surfaceRecord?.(name, null);
  };

  const tryPost = (state, text) => {
    try {
      return state.handle.post(text) !== false;
    } catch (err) {
      if (!state.closed && active === state) options.onError?.(err);
      return null;
    }
  };

  const flushPosts = (state) => {
    if (!state || state.closed || !state.ready || active !== state || !state.handle) return;
    while (state.queue.length > 0) {
      if (state.closed || !state.ready || active !== state) return;
      if (tryPost(state, state.queue[0]) !== true) return; // keep front; never drop on refusal
      state.queue.shift();
    }
  };

  const enqueuePost = (text) => {
    if (active && !active.closed) {
      if (active.ready && active.handle && active.queue.length === 0) {
        const res = tryPost(active, text);
        if (res === true) return true;
        if (res === false && active.queue.length < MAX_PENDING_POSTS) active.queue.push(text);
        return false;
      }
      if (active.queue.length < MAX_PENDING_POSTS) active.queue.push(text);
      if (active.ready) flushPosts(active);
      return true;
    }
    if (!hasMountedOnce && preMountQueue.length < MAX_PENDING_POSTS) {
      preMountQueue.push(text);
      return true;
    }
    return false;
  };

  const mountSurface = (id, surfaceName, _values) => {
    if (surfaceName !== name) return;
    if (active && active.id === id && !active.closed) return;
    detachActive();

    const token = ++nextToken;
    const queue = !hasMountedOnce ? preMountQueue.splice(0, MAX_PENDING_POSTS) : [];
    hasMountedOnce = true;

    const state = { token, id, handle: null, ready: false, closed: false, handleClosed: false, queue };
    active = state;

    const isLive = () => !state.closed && active === state && active.token === token;
    const doc = globalThis.document;
    const canvas =
      options.canvas ??
      exact.views?.get(id) ??
      doc?.querySelector?.(`canvas[data-exact-world="${name}"]`) ??
      doc?.querySelector?.('[data-testid="world-canvas"] canvas') ??
      doc?.querySelector?.('[data-testid="world-canvas"]') ??
      null;

    const handle = mount(canvas, {
      ...options,
      onRecord(record, seq) {
        if (!isLive()) return;
        const json = extract(record);
        if (typeof json === 'string') exact.surfaceRecord?.(name, json);
        options.onRecord?.(record, seq);
      },
      onError(err) {
        if (isLive()) options.onError?.(err);
      },
      onRefused(reason) {
        if (isLive()) options.onRefused?.(reason);
      },
    });
    state.handle = handle;

    if (!isLive()) {
      closeHandleOnce(state);
      readyPromise = Promise.resolve(false);
      return;
    }

    readyPromise = Promise.resolve(handle?.ready).then(
      (ok) => {
        if (!isLive()) {
          closeHandleOnce(state);
          return false;
        }
        if (ok) {
          state.ready = true;
          flushPosts(state);
          return true;
        }
        return false;
      },
      (err) => {
        if (!isLive()) closeHandleOnce(state);
        else options.onError?.(err);
        return false;
      },
    );
  };

  const destroySurface = (id) => {
    if (active && active.id === id) detachActive();
  };

  exact.gpu = {
    surface: mountSurface,
    post(surfaceName, text, _at) {
      if (surfaceName === name) enqueuePost(text);
    },
    destroy: destroySurface,
    settled: () => readyPromise.then(() => []),
  };

  // Drain any pending surfaces or posts queued before the bridge attached.
  if (Array.isArray(exact.pendingPosts)) {
    exact.pendingPosts = exact.pendingPosts.filter((item) => {
      if (item.name === name) {
        enqueuePost(item.text);
        return false;
      }
      return true;
    });
  }
  if (Array.isArray(exact.pendingSurfaces)) {
    for (const item of exact.pendingSurfaces) {
      if (item.name === name) mountSurface(item.id, item.name, item.values);
    }
  }

  return {
    get handle() { return active?.handle ?? null; },
    get token() { return active?.token ?? 0; },
    get pendingCount() { return active ? active.queue.length : preMountQueue.length; },
    get ready() { return readyPromise; },
    flush() { if (active) flushPosts(active); },
    close() {
      if (active) detachActive();
      else preMountQueue.length = 0;
    },
  };
}

/** Older app imports also accept a HUD object identified by its first numeric field. */
export function withFlatHud(field) {
  const extract = record => extractHudJson(record) ??
    (typeof record?.[field] === 'number' ? JSON.stringify(record) : null);
  return {
    extractHudJson: extract,
    attachWorldBridge: options => attachWorldBridge({ extract, ...options }),
  };
}

/** Bind both the page's mount() and the older open() adapter to the same page inputs. */
export function mountAdapters(command) {
  function keyTarget({ ownerDocument = globalThis.document } = {}) {
    return ownerDocument?.body ?? ownerDocument?.documentElement;
  }

  function managedMount(start, send) {
    return (canvas, options = {}) => {
      let closed = false;
      let inner = null;
      const isClosed = () => closed;
      const closeInner = () => {
        const handle = inner;
        inner = null;
        handle?.close?.();
      };
      const ready = (async () => {
        try {
          const started = await start(canvas, options, isClosed, (h) => { inner = h; });
          if (closed) {
            closeInner();
            return false;
          }
          return Boolean(started);
        } catch (err) {
          if (!closed) options.onError?.(err);
          return false;
        }
      })();
      return {
        ready,
        post(text) {
          if (closed || !inner) return false;
          return send(inner, text, options, isClosed);
        },
        close() {
          if (closed) return;
          closed = true;
          closeInner();
        },
      };
    };
  }

  /** Single-source host mount adapter for async `open(canvas, opts)` handles:
   *  forwards raw command strings to the page's command topic, passes `hud_json` through,
   *  and closes late-resolving handles exactly once (LLP 1225.003 D1/D3). */
  function createHostMount(openFn) {
    return managedMount(
      async (canvas, options, isClosed, setInner) => {
        let seq = 0;
        const game = await openFn(canvas, {
          keyTarget: options.keyTarget ?? keyTarget(canvas),
          onPublish(key, value) {
            if (!isClosed() && key === 'hud_json' && typeof value === 'string') {
              options.onRecord?.({ hud_json: value }, ++seq);
            }
          },
          onError(err) {
            if (!isClosed()) options.onError?.(err);
          },
        });
        setInner(game);
        return Boolean(game);
      },
      (game, text, options, isClosed) => {
        if (typeof text !== 'string') return false;
        const refuse = (err) => { if (!isClosed()) options.onRefused?.(String(err)); };
        try {
          const out = game.send(command, text);
          if (out && typeof out.catch === 'function') out.catch(refuse);
          return true;
        } catch (err) {
          refuse(err);
          return false;
        }
      },
    );
  }

  /** Per-mount lifecycle wrapper around an async module loader (`import('./world/embed.mjs')`)
   *  ensuring close before import prevents mount/open and late handles close exactly once. */
  function createLazyMount(loadModule) {
    return managedMount(
      async (canvas, options, isClosed, setInner) => {
        const mod = await loadModule();
        if (isClosed() || !mod) return false;
        const guardedOptions = {
          ...options,
          keyTarget: options.keyTarget ?? keyTarget(canvas),
          onRecord: (record, seq) => { if (!isClosed()) options.onRecord?.(record, seq); },
          onError: (err) => { if (!isClosed()) options.onError?.(err); },
          onRefused: (reason) => { if (!isClosed()) options.onRefused?.(reason); },
        };
        let inner;
        if (typeof mod.mount === 'function') inner = mod.mount(canvas, guardedOptions);
        else if (typeof mod.open === 'function') inner = createHostMount(mod.open)(canvas, guardedOptions);
        else throw new Error('world module exports neither mount() nor open()');
        setInner(inner);
        // A synchronous publication from mount() can already have destroyed the surface.
        if (isClosed()) return false;
        return Boolean(await inner.ready);
      },
      (inner, text) => inner.post(text),
    );
  }

  return { createLazyMount, createHostMount };
}
