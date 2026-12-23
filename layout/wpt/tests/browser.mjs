// Replay admitted documents with the pinned checker and harness, each beside
// the converter's reading of it.
//
// Standard input holds every file the browser may load, framed as the
// manifest digest reads them: a UTF-8 path, a zero byte, the length as an
// unsigned 64-bit big-endian integer, then the bytes. Nothing else is served.
// Each document argument is followed by its font policy. With check-ahem
// the sole face must be loaded at every check in both documents.
// The reading is served at `<document>.exact-reading.html`. Each pair reports `pass`,
// `reading-differs` (the browser sees different boxes or size expectations
// or drops a declaration of the reading) or `fails` (the original
// does not pass its own checker at 800 by 600 without scrollbars).
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { chromiumSandboxArgs } from "../../../tools/browser/launch.mjs";

const [executable, ...pages] = process.argv.slice(2);
const READING = ".exact-reading.html";
const files = new Map();
{
  const input = new Uint8Array(await Bun.stdin.arrayBuffer());
  const view = new DataView(input.buffer, input.byteOffset, input.byteLength);
  const decoder = new TextDecoder("utf-8", { fatal: true });
  for (let at = 0; at < input.length;) {
    const end = input.indexOf(0, at);
    if (end < 0 || end + 9 > input.length) throw new Error("truncated file frame");
    const path = decoder.decode(input.subarray(at, end));
    const length = Number(view.getBigUint64(end + 1));
    at = end + 9 + length;
    if (at > input.length) throw new Error("truncated file " + path);
    if (files.has(path)) throw new Error("duplicate file " + path);
    files.set(path, input.subarray(end + 9, at));
  }
}
const types = {
  ".html": "text/html",
  ".htm": "text/html",
  ".css": "text/css",
  ".js": "text/javascript; charset=utf-8",
  ".ttf": "font/ttf",
  ".png": "image/png",
  ".gif": "image/gif",
  ".svg": "image/svg+xml",
};
const server = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  fetch(request) {
    const path = decodeURIComponent(new URL(request.url).pathname).slice(1);
    const bytes = files.get(path);
    if (!bytes) return new Response(null, { status: 404 });
    const type = path.endsWith(READING) ? "text/html; charset=utf-8" : types[extname(path)];
    return new Response(bytes, { headers: { "Content-Type": type ?? "application/octet-stream" } });
  },
});
const profile = await mkdtemp(join(tmpdir(), "wpt-browser-"));
const child = spawn(executable, [
  ...chromiumSandboxArgs(),
  // The pinned profile reserves no scrollbar space. macOS preferences can
  // select classic scrollbars. Hiding them still leaves a stable root gutter.
  ...(process.platform === "darwin" ? ["--enable-features=OverlayScrollbar:mode/overlay"] : []),
  // Linux headless Chrome otherwise reserves 15 CSS px on each scrolling axis.
  ...(process.platform === "linux" ? ["--hide-scrollbars"] : []),
  "--no-first-run",
  "--disable-background-networking",
  "--disable-crash-reporter",
  "--disable-breakpad",
  "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
  "--remote-debugging-port=0",
  "--user-data-dir=" + profile,
  "about:blank",
], { stdio: ["ignore", "ignore", "pipe"] });

let socket;
try {
  let stderr = "";
  const endpoint = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("browser startup timed out")), 10000);
    child.once("error", reject);
    child.once("exit", (code) => reject(new Error("browser exited " + code + "\n" + stderr)));
    child.stderr.on("data", (chunk) => {
      stderr = (stderr + chunk).slice(-4096);
      const match = /DevTools listening on (ws:\/\/[^\s]+)/u.exec(stderr);
      if (match) {
        clearTimeout(timer);
        resolve(match[1]);
      }
    });
  });
  const [page] = await (await fetch("http://" + new URL(endpoint).host + "/json/list", {
    signal: AbortSignal.timeout(3000),
  })).json();
  socket = new WebSocket(page.webSocketDebuggerUrl);
  await once(socket, "open", { signal: AbortSignal.timeout(3000) });
  const pending = new Map();
  let sequence = 0;
  socket.addEventListener("message", ({ data }) => {
    const reply = JSON.parse(data);
    pending.get(reply.id)?.(reply);
  });
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++sequence;
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(method + " timed out"));
    }, 5000);
    pending.set(id, (reply) => {
      clearTimeout(timer);
      pending.delete(id);
      if (reply.error) reject(new Error(JSON.stringify(reply.error)));
      else resolve(reply.result);
    });
    socket.send(JSON.stringify({ id, method, params }));
  });
  const { product } = await send("Browser.getVersion");
  console.error(product);
  await send("Page.enable");
  await send("Network.enable");
  await send("Network.setBlockedURLs", { urls: ["https://*"] });
  await send("Emulation.setDeviceMetricsOverride", {
    width: 800, height: 600, deviceScaleFactor: 1, mobile: false,
  });
  // At each call, record the viewport and the geometry of every node the
  // checker visits (each selected node's parent, then its subtree).
  await send("Page.addScriptToEvaluateOnNewDocument", { source: `
    (() => {
      let checker;
      let ahemLoaded = true;
      const viewports = [];
      const calls = [];
      const observe = (node) => {
        if (!(node instanceof Element)) return null;
        const r = node.getBoundingClientRect();
        const s = getComputedStyle(node);
        // A block between inline fragments can hide a changed edge in their union.
        const fragments = s.display === "inline"
          ? Array.from(node.getClientRects(), box => [box.x, box.y, box.width, box.height])
          : null;
        return [node.localName, node.offsetWidth, node.offsetHeight, node.offsetLeft, node.offsetTop,
          node.clientWidth, node.clientHeight, node.clientLeft, node.clientTop,
          node.scrollWidth, node.scrollHeight, r.x, r.y, r.width, r.height, s.display,
          s.paddingTop, s.paddingRight, s.paddingBottom, s.paddingLeft,
          s.marginTop, s.marginRight, s.marginBottom, s.marginLeft,
          node.getAttribute("data-expected-width"), node.getAttribute("data-expected-height"),
          node.getAttribute("data-expected-client-width"), node.getAttribute("data-expected-client-height"),
          node.localName === "input" ? node.value : null, fragments];
      };
      Object.defineProperty(window, "checkLayout", {
        configurable: true,
        get() { return checker; },
        set(checkLayout) {
          checker = function (...args) {
            // A load handler can run before the font set's ready promise.
            // Observe the face before the first layout read, without waiting.
            const [face] = document.fonts;
            ahemLoaded &&= document.fonts.size === 1 &&
              face.family === "Ahem" && face.status === "loaded";
            const root = document.documentElement;
            viewports.push([root.clientWidth, root.clientHeight, root.scrollWidth, root.scrollHeight,
              window.innerWidth, window.innerHeight]);
            let visits = null;
            try {
              visits = [...document.querySelectorAll(args[0])].map(
                (node) => [node.parentNode, node, ...node.querySelectorAll("*")].map(observe));
            } catch {}
            calls.push(visits);
            return Reflect.apply(checkLayout, this, args);
          };
        },
      });
      document.addEventListener("DOMContentLoaded", () => {
        if (typeof add_completion_callback === "function") {
          // The harness appends its own results stylesheet after load.
          const sheets = document.querySelectorAll("head > style");
          add_completion_callback((tests, harness) => {
            window.wptResult = {
              tests: tests.length,
              failures: tests.filter(test => test.status !== 0).map(test => test.message.split("\\n").at(-1)),
              status: harness.status,
              ahemLoaded,
              viewports,
              calls,
            };
            Object.defineProperty(window.wptResult, "sheets", { value: sheets });
          });
        }
      });
    })();` });

  // A declaration the browser drops is one the reading states and the browser does not use.
  const DROPPED = `(() => {
    const dropped = [...document.querySelectorAll("*")].flatMap((element) =>
      (element.getAttribute("style") ?? "").split(";").map((s) => s.trim()).filter(Boolean)
        .map((declaration) => declaration.slice(0, declaration.indexOf(":")).trim())
        .filter((name) => element.style.getPropertyValue(name) === "")
        .map((name) => element.localName + " " + name));
    // The reading emits flat rules. Parse each declaration alone because
    // all:revert can give a discarded longhand a nonempty CSSOM value.
    const probe = document.createElement("div").style;
    for (const element of window.wptResult.sheets) {
      if (!element.textContent.includes("{")) continue;
      const rules = element.textContent.split("}");
      if (rules.pop() !== "" || rules.length !== element.sheet?.cssRules.length) {
        dropped.push("stylesheet rule");
        continue;
      }
      for (const rule of rules) {
        const [selector, body] = rule.split("{");
        for (const declaration of body.split(";").filter(Boolean)) {
          probe.cssText = declaration;
          if (!probe.length) dropped.push(selector + " " + declaration);
        }
      }
    }
    return dropped;
  })()`;

  const run = async (relative, extra) => {
    const url = new URL(relative.split("/").map(encodeURIComponent).join("/"), server.url).href;
    await send("Page.navigate", { url });
    for (let attempt = 0; attempt < 100; attempt++) {
      const reply = await send("Runtime.evaluate", {
        expression: "location.href === " + JSON.stringify(url) + " && window.wptResult",
        returnByValue: true,
      });
      const result = reply.result?.value;
      if (result) {
        if (extra) {
          result.dropped = (await send("Runtime.evaluate", { expression: extra, returnByValue: true }))
            .result?.value;
        }
        return result;
      }
      await Bun.sleep(25);
    }
    return null;
  };

  console.log("file\tbrowser\tharness-tests\tcalls");
  for (let i = 0; i < pages.length; i += 2) {
    const relative = pages[i];
    const font = pages[i + 1];
    if (font !== "standard" && font !== "check-ahem") {
      throw new Error("missing font policy for " + relative);
    }
    if (!files.has(relative) || !files.has(relative + READING)) {
      throw new Error(relative + " or its reading was not supplied");
    }
    const result = await run(relative);
    const tests = result?.tests ?? 0;
    const calls = result?.calls.length ?? 0;
    let status = "pass";
    if (!result || result.status !== 0 || result.tests === 0 || result.failures.length !== 0 ||
        (font === "check-ahem" && !result.ahemLoaded) ||
        result.viewports.length === 0 ||
        result.viewports.some(([w, h, sw, sh, iw, ih]) =>
          w !== 800 || h !== 600 || sw !== 800 || sh !== 600 || iw !== 800 || ih !== 600)) {
      status = "fails";
      console.error(relative, JSON.stringify(result ?? "harness did not complete").slice(0, 2000));
    } else {
      const reading = await run(relative + READING, DROPPED);
      const original = JSON.stringify([result.viewports, result.calls]);
      if (!reading || reading.dropped?.length !== 0 ||
          (font === "check-ahem" && !reading.ahemLoaded) ||
          JSON.stringify([reading.viewports, reading.calls]) !== original) {
        status = "reading-differs";
        console.error(relative, "reading", JSON.stringify(reading ? {
          ahemLoaded: reading.ahemLoaded,
          dropped: reading.dropped,
          first: firstDifference(result.calls, reading.calls),
          viewports: [result.viewports, reading.viewports],
        } : "harness did not complete").slice(0, 2000));
      }
    }
    console.log(`${relative}\t${status}\t${tests}\t${calls}`);
  }
} finally {
  socket?.close();
  if (child.pid && child.exitCode === null && child.signalCode === null) {
    child.kill();
    await once(child, "exit");
  }
  server.stop(true);
  await rm(profile, { recursive: true, force: true });
}

function firstDifference(original, reading) {
  for (let call = 0; call < Math.max(original.length, reading.length); call++) {
    const a = original[call] ?? [];
    const b = reading[call] ?? [];
    for (let target = 0; target < Math.max(a?.length ?? 0, b?.length ?? 0); target++) {
      const x = a?.[target] ?? [];
      const y = b?.[target] ?? [];
      for (let visit = 0; visit < Math.max(x.length, y.length); visit++) {
        if (JSON.stringify(x[visit]) !== JSON.stringify(y[visit])) {
          return { call, target, visit, original: x[visit], reading: y[visit] };
        }
      }
    }
  }
  return null;
}
