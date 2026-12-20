// Session-scoped Web adapter for `@exact/device`
// (LLP 1172.008 E2/E3/E7/E12, LLP 1209.003 D1).
// Zero process-wide mutable state (P12); every listener and timer is removed on `destroy()`.
// Network reads follow the shared settle rule: the first network signal settles the
// session; before it a read waits up to `NETWORK_SETTLE_BOUND_MS`, then answers `unknown`
// with reachability `null`; once settled, a reachable link of unknown type stays online.

export const PACKAGE_ID = "@exact/device";
export const SLICE_NAME = "core";
export const NETWORK_SETTLE_BOUND_MS = 500;
export const COALESCE_WINDOW_MS = 16;

function sessionDestroyedError() {
  const err = new Error(`${PACKAGE_ID} session is destroyed`);
  err.code = "SESSION_DESTROYED";
  return err;
}

/** The browser may withhold the architecture or reject the request. */
async function architectureHint(nav) {
  try {
    return (await nav.userAgentData.getHighEntropyValues(["architecture"])).architecture ?? "";
  } catch {
    return "";
  }
}

function classifyArch(nav, hint) {
  const raw = String(hint || (nav?.platform ?? "wasm")).toLowerCase();
  if (raw.includes("arm") || raw.includes("aarch64")) return "aarch64";
  if (raw.includes("64") || raw.includes("x86") || raw.includes("intel")) return "x86_64";
  return "web";
}

const TRANSPORTS = new Set(["wifi", "cellular", "ethernet", "none"]);

/** The page's network as the browser reports it; `null` when it reports nothing. */
function readNetwork(nav) {
  const online = nav?.onLine;
  const conn = nav?.connection;
  const type = String(conn?.type ?? "").toLowerCase();
  if (typeof online !== "boolean" && !TRANSPORTS.has(type)) return null;
  const saveData = Boolean(conn?.saveData);
  if (online === false || type === "none") {
    return { connection: "none", isInternetReachable: false, saveData };
  }
  return {
    connection: TRANSPORTS.has(type) ? type : "unknown",
    isInternetReachable: typeof online === "boolean" ? online : null,
    saveData,
  };
}

const UNSETTLED = Object.freeze({ connection: "unknown", isInternetReachable: null, saveData: false });

/**
 * Creates a session-scoped `@exact/device` web host instance.
 * `env.window` (or `env`) owns the event listeners and the timers, which are called as its
 * methods; `env.nowMs()` is the session clock.
 */
export function createDeviceSession(env = globalThis) {
  const nav = env?.navigator ?? {};
  const win = env?.window ?? env;
  const timerHost = typeof win?.setTimeout === "function" ? win : env;
  const hasTimers = typeof timerHost?.setTimeout === "function";
  const nowFn = typeof env?.nowMs === "function" ? env.nowMs : () => Date.now();
  const startedAtMs = nowFn();

  let destroyed = false;
  let hintRequest, releaseHint;
  let currentNetwork = readNetwork(nav);
  let pendingSnapshot = null;
  let flushTimer = null;
  const subscribers = new Set();
  // Reads waiting for the first signal: each `{ resolve, timer }`.
  const waiting = new Set();

  function settledNetwork() {
    if (currentNetwork) return { ...currentNetwork };
    if (nowFn() - startedAtMs >= NETWORK_SETTLE_BOUND_MS) return { ...UNSETTLED };
    return null;
  }

  /** `atBound`: the bound's timer fired, so an unsettled read answers now. */
  function answerWaiting(atBound = false) {
    const answer = settledNetwork() ?? (atBound ? { ...UNSETTLED } : null);
    if (!answer) return;
    for (const w of waiting) {
      if (w.timer !== null) timerHost.clearTimeout(w.timer);
      w.resolve({ ...answer });
    }
    waiting.clear();
  }

  function flushPending() {
    flushTimer = null;
    if (destroyed || !pendingSnapshot) return;
    const snap = pendingSnapshot;
    pendingSnapshot = null;
    for (const fn of subscribers) {
      fn({ ...snap });
    }
  }

  function scheduleUpdate(snapshot) {
    if (destroyed || !snapshot) return;
    currentNetwork = { ...snapshot };
    pendingSnapshot = currentNetwork;
    answerWaiting();
    if (flushTimer !== null) return;
    if (hasTimers) {
      flushTimer = timerHost.setTimeout(flushPending, COALESCE_WINDOW_MS);
    } else {
      flushPending();
    }
  }

  const onNetworkSignal = () => {
    scheduleUpdate(readNetwork(nav));
  };

  if (typeof win?.addEventListener === "function") {
    win.addEventListener("online", onNetworkSignal);
    win.addEventListener("offline", onNetworkSignal);
  }
  const conn = nav?.connection;
  if (typeof conn?.addEventListener === "function") {
    conn.addEventListener("change", onNetworkSignal);
  }

  return {
    packageId: PACKAGE_ID,
    sliceName: SLICE_NAME,

    async getInfo() {
      if (destroyed) throw sessionDestroyedError();
      let hint;
      if (typeof nav.userAgentData?.getHighEntropyValues === "function") {
        // Share the static hint. The browser request cannot be aborted, so destroy
        // releases readers even if the browser never answers.
        hintRequest ??= new Promise((resolve) => {
          releaseHint = resolve;
          architectureHint(nav).then(resolve);
        });
        hint = await hintRequest;
        if (destroyed) throw sessionDestroyedError();
      }
      const rawCpus = Number(nav?.hardwareConcurrency ?? 1);
      const logicalCpus = Number.isFinite(rawCpus) && rawCpus >= 1 ? Math.floor(rawCpus) : 1;
      return { os: "web", arch: classifyArch(nav, hint), logicalCpus };
    },

    /** Answers the settled network, or waits for the first signal up to the bound. */
    getNetwork() {
      if (destroyed) return Promise.reject(sessionDestroyedError());
      const answer = settledNetwork();
      if (answer) return Promise.resolve(answer);
      // With no timer to bound the wait, the read cannot wait at all.
      if (!hasTimers) return Promise.resolve({ ...UNSETTLED });
      return new Promise((resolve) => {
        const remaining = Math.max(0, startedAtMs + NETWORK_SETTLE_BOUND_MS - nowFn());
        const w = { resolve, timer: null };
        w.timer = timerHost.setTimeout(() => answerWaiting(true), remaining);
        waiting.add(w);
      });
    },

    subscribeNetworkChanges(handler) {
      if (destroyed) throw sessionDestroyedError();
      subscribers.add(handler);
      return () => subscribers.delete(handler);
    },

    destroy() {
      if (destroyed) return;
      destroyed = true;
      releaseHint?.();
      pendingSnapshot = null;
      if (flushTimer !== null) timerHost.clearTimeout(flushTimer);
      flushTimer = null;
      for (const w of waiting) {
        if (w.timer !== null) timerHost.clearTimeout(w.timer);
        w.resolve(Promise.reject(sessionDestroyedError()));
      }
      waiting.clear();
      subscribers.clear();
      if (typeof win?.removeEventListener === "function") {
        win.removeEventListener("online", onNetworkSignal);
        win.removeEventListener("offline", onNetworkSignal);
      }
      if (typeof conn?.removeEventListener === "function") {
        conn.removeEventListener("change", onNetworkSignal);
      }
    },

    isDestroyed() {
      return destroyed;
    },
  };
}

/** The web host's entry point (`host/web-js/modules.js`): one session per page. */
export function implementation(context) {
  return createDeviceSession({
    window: globalThis,
    navigator: globalThis.navigator,
    nowMs: typeof context?.now === "function" ? () => context.now() : () => Date.now(),
  });
}
