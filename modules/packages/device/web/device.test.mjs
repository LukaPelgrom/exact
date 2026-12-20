import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import {
  COALESCE_WINDOW_MS,
  createDeviceSession,
  implementation,
  NETWORK_SETTLE_BOUND_MS,
  PACKAGE_ID,
} from "./device.mjs";

const SOURCE = readFileSync(new URL("./device.mjs", import.meta.url), "utf8");

let seeds = 0;

/**
 * Imports a copy of the adapter with `anchor` (present exactly once) replaced. The copy is
 * a `data:` module (the adapter imports nothing), so no file is written.
 */
async function seeded(anchor, replacement) {
  expect(SOURCE.split(anchor).length - 1).toBe(1);
  seeds += 1;
  const source = `${SOURCE.replace(anchor, replacement)}\n// seed ${seeds}\n`;
  return import(`data:text/javascript;base64,${Buffer.from(source).toString("base64")}`);
}

function makeTarget() {
  const listeners = new Map();
  return {
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener(type, fn) {
      listeners.get(type)?.delete(fn);
    },
    dispatch(type) {
      for (const fn of listeners.get(type) ?? []) fn();
    },
    listenerCount(type) {
      return listeners.get(type)?.size ?? 0;
    },
  };
}

/**
 * A window with a session clock whose timers behave as a browser's: `setTimeout` and
 * `clearTimeout` throw `TypeError: Illegal invocation` unless called on the window.
 */
function makeWindow() {
  const timers = new Map();
  let next = 0;
  const win = Object.assign(makeTarget(), {
    now: 0,
    requests: 0,
    setTimeout(fn, ms) {
      if (this !== win) throw new TypeError("Illegal invocation");
      win.requests += 1;
      next += 1;
      timers.set(next, { fn, at: win.now + ms });
      return next;
    },
    clearTimeout(id) {
      if (this !== win) throw new TypeError("Illegal invocation");
      timers.delete(id);
    },
    /** Moves the clock to `ms` and runs every timer then due. */
    advanceTo(ms) {
      win.now = ms;
      for (const [id, t] of [...timers]) {
        if (t.at <= ms && timers.has(id)) {
          timers.delete(id);
          t.fn();
        }
      }
    },
    timerCount() {
      return timers.size;
    },
  });
  return win;
}

function makeEnv(navigator) {
  const win = makeWindow();
  return { win, env: { window: win, navigator, nowMs: () => win.now } };
}

/** Resolves to the promise's value, or `"pending"` if it has not settled yet. */
async function peek(promise) {
  const marker = Symbol("pending");
  const value = await Promise.race([promise, Promise.resolve(marker)]);
  return value === marker ? "pending" : value;
}

/**
 * The settle rule:
 * 1. with nothing reported yet, a read waits and the first network signal answers it;
 * 2. with no signal, a read answers `unknown` / `null` at the bound and not before;
 * 3. a reachable link of unknown type (a VPN) reads online, and still does past the bound.
 */
async function checkSettle(create) {
  const conn = Object.assign(makeTarget(), { type: "", saveData: false });
  const nav = { onLine: undefined, connection: conn };
  const a = makeEnv(nav);
  const sa = create(a.env);
  const waiting = sa.getNetwork();
  expect(await peek(waiting)).toBe("pending");
  nav.onLine = true;
  conn.type = "wifi";
  conn.dispatch("change");
  expect(await waiting).toEqual({ connection: "wifi", isInternetReachable: true, saveData: false });
  sa.destroy();

  const b = makeEnv({ connection: { type: "", saveData: false } });
  const sb = create(b.env);
  const unsettled = sb.getNetwork();
  b.win.advanceTo(NETWORK_SETTLE_BOUND_MS - 1);
  expect(await peek(unsettled)).toBe("pending");
  b.win.advanceTo(NETWORK_SETTLE_BOUND_MS);
  expect(await unsettled).toEqual({ connection: "unknown", isInternetReachable: null, saveData: false });
  sb.destroy();

  const c = makeEnv({ onLine: true, connection: { type: "bluetooth", saveData: false } });
  const sc = create(c.env);
  const vpn = { connection: "unknown", isInternetReachable: true, saveData: false };
  expect(await peek(sc.getNetwork())).toEqual(vpn);
  c.win.advanceTo(NETWORK_SETTLE_BOUND_MS + 100);
  expect(await peek(sc.getNetwork())).toEqual(vpn);
  sc.destroy();
}

/** Bursts of `perWindow` signals in each of `windows` windows, then idle windows. */
function runLaw(create, perWindow, windows) {
  const conn = Object.assign(makeTarget(), { type: "wifi", saveData: false });
  const { win, env } = makeEnv({ onLine: true, connection: conn });
  const session = create(env);
  let emissions = 0;
  session.subscribeNetworkChanges(() => {
    emissions += 1;
  });
  const started = performance.now();
  for (let w = 0; w < windows; w += 1) {
    for (let p = 0; p < perWindow; p += 1) {
      conn.type = (w + p) % 2 === 0 ? "wifi" : "cellular";
      conn.dispatch("change");
    }
    win.advanceTo((w + 1) * COALESCE_WINDOW_MS);
  }
  const afterBursts = emissions;
  for (let w = windows; w < 2 * windows; w += 1) win.advanceTo((w + 1) * COALESCE_WINDOW_MS);
  const ms = performance.now() - started;
  session.destroy();
  return { signals: perWindow * windows, windows, timers: win.requests, emissions: afterBursts, idle: emissions - afterBursts, ms };
}

/**
 * Cost law of `networkChanges`: P signals over W coalescing windows cost P constant-time
 * writes of one pending slot, one timer and one emission per window that had a signal,
 * and nothing in windows without one.
 */
function checkLaw(create) {
  for (const r of [runLaw(create, 4, 8), runLaw(create, 32, 64)]) {
    console.log(`device networkChanges law: ${JSON.stringify(r)}`);
    expect(r.timers).toBe(r.windows);
    expect(r.emissions).toBe(r.windows);
    expect(r.idle).toBe(0);
  }
}

describe("@exact/device web adapter", () => {
  test("reads device info, coalesces network bursts, and tears down cleanly on destroy", async () => {
    const conn = Object.assign(makeTarget(), { type: "cellular", saveData: true });
    const { win, env } = makeEnv({ hardwareConcurrency: 8, platform: "MacIntel", onLine: true, connection: conn });
    const session = createDeviceSession(env);
    expect(await session.getInfo()).toEqual({ os: "web", arch: "x86_64", logicalCpus: 8 });

    const seen = [];
    session.subscribeNetworkChanges((snap) => seen.push(snap));
    conn.type = "wifi";
    conn.saveData = false;
    conn.dispatch("change");
    conn.type = "ethernet";
    conn.dispatch("change");
    expect(seen.length).toBe(0);
    win.advanceTo(COALESCE_WINDOW_MS);
    expect(seen).toEqual([{ connection: "ethernet", isInternetReachable: true, saveData: false }]);

    expect(win.listenerCount("online")).toBe(1);
    expect(conn.listenerCount("change")).toBe(1);
    session.destroy();
    expect(session.isDestroyed()).toBe(true);
    expect(win.listenerCount("online")).toBe(0);
    expect(win.listenerCount("offline")).toBe(0);
    expect(conn.listenerCount("change")).toBe(0);
    await expect(session.getInfo()).rejects.toMatchObject({ code: "SESSION_DESTROYED" });
    await expect(session.getNetwork()).rejects.toMatchObject({ code: "SESSION_DESTROYED" });
  });

  test("arch is the browser's architecture hint, and the platform where it gives none", async () => {
    // Every Mac's `navigator.platform` is "MacIntel", and `NavigatorUAData` has no
    // `architecture` member: only `getHighEntropyValues` answers it.
    const archOf = async (platform, getHighEntropyValues) => {
      const { env } = makeEnv({ platform, onLine: true, userAgentData: { getHighEntropyValues } });
      const session = createDeviceSession(env);
      const { arch } = await session.getInfo();
      session.destroy();
      return arch;
    };
    const hint = (architecture) => async (names) => (names.includes("architecture") ? { architecture } : {});
    expect(await archOf("MacIntel", hint("arm"))).toBe("aarch64");
    expect(await archOf("Win32", hint("x86"))).toBe("x86_64");
    expect(await archOf("MacIntel", hint(""))).toBe("x86_64");
    expect(await archOf("MacIntel", async () => ({}))).toBe("x86_64");
    expect(await archOf("MacIntel", () => Promise.reject(new Error("refused")))).toBe("x86_64");
  });

  test("destroy rejects all reads waiting for the same architecture hint", async () => {
    let requests = 0;
    const userAgentData = {
      getHighEntropyValues() {
        requests += 1;
        return new Promise(() => {});
      },
    };
    const { env } = makeEnv({ platform: "MacIntel", userAgentData });
    const session = createDeviceSession(env);
    const read = () => session.getInfo().catch((error) => error.code);
    const reads = Promise.all([read(), read()]);
    session.destroy();
    await new Promise(setImmediate);
    expect(await peek(reads)).toEqual(["SESSION_DESTROYED", "SESSION_DESTROYED"]);
    expect(requests).toBe(1);
  });

  test("network reads follow the settle rule", async () => {
    await checkSettle(createDeviceSession);
  });

  test("seeded: settling only on a known transport takes a VPN offline past the bound", async () => {
    const m = await seeded(
      "if (currentNetwork) return { ...currentNetwork };",
      'if (currentNetwork && currentNetwork.connection !== "unknown") return { ...currentNetwork };',
    );
    await expect(checkSettle(m.createDeviceSession)).rejects.toThrow("toEqual");
  });

  test("seeded: reading an online page of unknown type as wifi misreports a VPN", async () => {
    const m = await seeded(
      'connection: TRANSPORTS.has(type) ? type : "unknown",',
      'connection: TRANSPORTS.has(type) ? type : online === true ? "wifi" : "unknown",',
    );
    await expect(checkSettle(m.createDeviceSession)).rejects.toThrow("toEqual");
  });

  test("seeded: a timer detached from its window throws Illegal invocation", async () => {
    const m = await seeded(
      "timerHost.setTimeout(flushPending, COALESCE_WINDOW_MS)",
      "(0, timerHost.setTimeout)(flushPending, COALESCE_WINDOW_MS)",
    );
    expect(() => runLaw(m.createDeviceSession, 1, 1)).toThrow("Illegal invocation");
  });

  test("destroy rejects a read still waiting for the network", async () => {
    const { win, env } = makeEnv({ connection: { type: "", saveData: false } });
    const session = createDeviceSession(env);
    const waiting = session.getNetwork();
    expect(win.timerCount()).toBe(1);
    session.destroy();
    await expect(waiting).rejects.toMatchObject({ code: "SESSION_DESTROYED" });
    expect(win.timerCount()).toBe(0);
  });

  test("networkChanges cost law holds at two sizes eight times apart", () => {
    checkLaw(createDeviceSession);
  });

  test("seeded: an uncoalesced networkChanges stream breaks the cost law", async () => {
    const m = await seeded("if (flushTimer !== null) return;", "");
    expect(() => checkLaw(m.createDeviceSession)).toThrow("toBe");
  });

  test("two concurrent sessions stay isolated", async () => {
    const a = makeEnv({ hardwareConcurrency: 2, onLine: true, connection: { type: "cellular", saveData: true } });
    const b = makeEnv({ hardwareConcurrency: 4, onLine: true, connection: { type: "wifi", saveData: false } });
    const sA = createDeviceSession(a.env);
    const sB = createDeviceSession(b.env);
    expect((await sA.getNetwork()).connection).toBe("cellular");
    expect((await sB.getNetwork()).connection).toBe("wifi");
    sA.destroy();
    expect((await sB.getInfo()).logicalCpus).toBe(4);
    expect(b.win.listenerCount("online")).toBe(1);
    sB.destroy();
  });

  test("implementation(context) is the web host's entry point", async () => {
    const impl = implementation({ now: () => 0 });
    expect(impl.packageId).toBe(PACKAGE_ID);
    expect((await impl.getInfo()).os).toBe("web");
    impl.destroy();
  });

  test("seeded: post-destroy network dispatch never reaches cleared subscribers", () => {
    const conn = Object.assign(makeTarget(), { type: "wifi", saveData: false });
    const { env } = makeEnv({ onLine: true, connection: conn });
    const session = createDeviceSession(env);
    let deliveries = 0;
    session.subscribeNetworkChanges(() => {
      deliveries += 1;
    });
    session.destroy();
    conn.type = "cellular";
    conn.dispatch("change");
    expect(deliveries).toBe(0);
  });
});
