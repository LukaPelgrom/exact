import {test, expect} from 'bun:test';
import {existsSync, mkdtempSync, readFileSync, rmSync, statSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {extname, join, resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');

function instrumentColdActivation(html) {
  let done = false;
  return html.replace(/<script>([\s\S]*?)<\/script>/g, (full, body) => {
    if (body.length < 3000 || done) return full;
    done = true;
    let out =
      'window.__TX={adoptCalls:0,adoptBails:0,coldHits:0,patchFresh:0,patchFreshHead:0,viewCalls:0,identityHits:0,attrLoops:0,preButtons:Array.from(document.querySelectorAll("button")),preArticles:Array.from(document.querySelectorAll("article"))};\n' +
      body;
    out = out.replace(
      'function adopt(parent,rows){',
      'function adopt(parent,rows){if(parent===r)window.__TX.adoptCalls++;',
    );
    out = out.replace(
      'if(children.length!==rows.length)return;',
      'if(children.length!==rows.length){window.__TX.adoptBails++;return;}',
    );
    out = out.replace(
      'if(k.length===live.length){coldKids=k;rows=live;}',
      'if(k.length===live.length){window.__TX.coldHits++;coldKids=k;rows=live;}',
    );
    out = out.replace(
      'if(node&&node._row===row){',
      'if(node&&node._row===row){window.__TX.identityHits++;',
    );
    out = out.replace(
      'for(const name in row.attrs){const value=row.attrs[name];',
      'window.__TX.attrLoops++;for(const name in row.attrs){const value=row.attrs[name];',
    );
    out = out.replace(
      'const fresh=!node;',
      'const fresh=!node;if(fresh){if(row.attrs?.["data-head"]!==undefined)window.__TX.patchFreshHead++;else window.__TX.patchFresh++;}',
    );
    out = out.replace(
      'prepared=view();',
      'window.__TX.viewCalls++;prepared=view();',
    );
    return `<script>${out}</script>`;
  });
}

function extractBootModule(html, dir) {
  const m = html.match(/<script type="importmap">([\s\S]*?)<\/script>/);
  if (!m) return null;
  const map = JSON.parse(m[1]);
  const entries = Object.entries(map.integrity || {});
  if (entries.length !== 1) return null;
  const path = entries[0][0].replace(/^\//, '');
  const full = join(dir, path);
  return existsSync(full) ? {path, src: readFileSync(full, 'utf8')} : null;
}

test('Waves 0-2 & Cold-Dormant Wake-Up, fast /order hydration, zero SSR destruction, parallel deferred nav, hoisted sibling mutations, SRI tamper refusal, and offline Back', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-tx-split-w2-'));
  let browser, server;
  try {
    const child = Bun.spawn(
      ['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'tx_split_adoption', 'build_tx_split_storefront_fixture', '--', '--nocapture'],
      {cwd: root, env: {...process.env, CARGO_INCREMENTAL: '0', EXACT_TX_SPLIT_OUT: dir}, stdout: 'pipe', stderr: 'inherit'},
    );
    const out = await new Response(child.stdout).text();
    expect(await child.exited, out).toBe(0);

    // 1. Static assertions on emitted HTML + Cold-Dormant boot modules (+ ).
    const homeHtml = readFileSync(join(dir, 'index.html'), 'utf8');
    const orderHtml = readFileSync(join(dir, 'order/index.html'), 'utf8');
    const cateringHtml = readFileSync(join(dir, 'catering/index.html'), 'utf8');
    const inlineScripts = (html) => [...html.matchAll(/<script\b[^>]*>([\s\S]*?)<\/script>/g)].map((m) => m[1]);
    const mainScript = (html) => inlineScripts(html).find((s) => s.length > 1500);
    const homeDoorJs = mainScript(homeHtml);
    const cateringDoorJs = mainScript(cateringHtml);
    const orderJs = mainScript(orderHtml);

    // `/` and `/catering` (no reactive Each, no tabs) use Cold-Dormant Wake-Up:
    // compact inline Wake-Up Door (< 3.2 KB raw), single-entry SRI importmap in <head>,
    // and full session activation in SRI-verified regions/<boot>.js with Merkle-chained hashes.
    const homeBoot = extractBootModule(homeHtml, dir);
    const cateringBoot = extractBootModule(cateringHtml, dir);
    expect(homeBoot, '/ extracts cold boot module').not.toBeNull();
    expect(cateringBoot, '/catering extracts cold boot module').not.toBeNull();
    expect(homeDoorJs.length, '/ inline Wake-Up Door stays compact').toBeLessThan(3200);
    expect(cateringDoorJs.length, '/catering inline Wake-Up Door stays compact').toBeLessThan(3200);
    expect(homeHtml.includes('data-k="n'), '/ strips redundant cold data-k="n..."').toBe(false);
    expect(cateringHtml.includes('data-k="n'), '/catering strips redundant cold data-k="n..."').toBe(false);
    expect(homeBoot.src.includes('regionHashes='), '/ boot module embeds Merkle-chained chunk hashes').toBe(true);
    expect(cateringBoot.src.includes('regionHashes='), '/catering boot module embeds Merkle-chained chunk hashes').toBe(true);

    // `/order` has reactive rows and tabs but no local state to retire.
    expect(extractBootModule(orderHtml, dir), '/order keeps multi-entry importmap (eager 0-RTT inline)').toBeNull();
    expect(orderJs.includes('function scopeRetire(old,next){const entries='), '/order retires cache entries').toBe(true);
    expect(orderJs.includes('scopeRefs'), '/order omits local reference counts').toBe(false);
    expect(orderJs.includes('JSON.parse(parentKey'), '/order eliminates JSON.parse in nested each keys').toBe(false);

    for (const [label, html, js] of [
      ['/', homeHtml, homeBoot.src],
      ['/order', orderHtml, orderJs],
      ['/catering', cateringHtml, cateringBoot.src],
    ]) {
      const headEnd = html.indexOf('</head>');
      const mapPos = html.indexOf('<script type="importmap">');
      expect(mapPos, `${label} importmap present`).toBeGreaterThan(0);
      expect(mapPos, `${label} importmap inside <head>`).toBeLessThan(headEnd);
      // Wave 1: dead resource & queue/parallel helpers pruned.
      expect(js.includes('function gates('), `${label} omits dead gates()`).toBe(false);
      expect(js.includes('function conclude('), `${label} omits dead conclude()`).toBe(false);
      expect(js.includes('function basis('), `${label} omits dead basis()`).toBe(false);
      // Wave 2A: keyed keep-markers emitted.
      expect(js.includes('keep:1'), `${label} emits keyed keep-markers`).toBe(true);
      // Wave 2B: full router & URL prelude deferred to regions/nav-<hash>.js.
      expect(js.includes('function routeMove('), `${label} defers routeMove`).toBe(false);
      expect(js.includes('function urlDecode('), `${label} defers urlDecode prelude`).toBe(false);
      expect(js.includes('regionNavPath='), `${label} wires deferred nav chunk`).toBe(true);
    }

    // Wave 1 + Wave 2A: `/` omits full catalog AND static featured copy!
    expect(homeHtml.includes('CATALOG_MARKER_5'), '/ HTML omits full catalog d1').toBe(false);
    expect(homeBoot.src.includes('CATALOG_MARKER_5'), '/ boot omits full catalog d1').toBe(false);
    expect(homeBoot.src.includes('CATALOG_MARKER_0'), '/ boot elides static featured cards into keep:1').toBe(false);
    expect(cateringHtml.includes('CATALOG_MARKER_5'), '/catering omits full catalog d1').toBe(false);
    expect(cateringBoot.src.includes('CATALOG_MARKER_5'), '/catering boot omits full catalog d1').toBe(false);
    expect(orderHtml.includes('CATALOG_MARKER_5'), '/order retains full catalog d1').toBe(true);

    // Wave 2C: sibling mutation endpoints hoisted out of cold documents!
    expect(homeBoot.src.includes('/api/vip'), '/ keeps own vip mutation').toBe(true);
    expect(homeBoot.src.includes('/api/order'), '/ hoists sibling order mutation').toBe(false);
    expect(homeBoot.src.includes('/api/catering'), '/ hoists sibling catering mutation').toBe(false);
    expect(orderJs.includes('/api/order'), '/order keeps own order mutation').toBe(true);
    expect(orderJs.includes('/api/vip'), '/order hoists sibling vip mutation').toBe(false);
    // Wave 3: `/order` excludes cold-absent modal `modifierNotes` and admits ordered early input!
    expect(orderHtml.includes('data-submit'), '/order admits ordered early input via cold-absent modal exclusion').toBe(true);
    expect(orderJs.includes('drain(') || orderJs.includes('controlActivate('), '/order links ordered early-input activation').toBe(true);

    let offline = false;
    let tamperBoot = false;
    let regionRequests = [];
    server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      async fetch(req) {
        const pathname = new URL(req.url).pathname;
        if (offline) {
          regionRequests.push({pathname, t: performance.now(), blocked: true});
          return new Response('offline', {status: 503});
        }
        if (pathname.startsWith('/regions/')) {
          regionRequests.push({pathname, t: performance.now(), blocked: false});
          // Simulate 40 ms network delay so parallel vs serial fetch timestamps are clearly distinct!
          await new Promise((r) => setTimeout(r, 40));
          if (tamperBoot && pathname === '/' + homeBoot.path) {
            return new Response('window.__TAMPERED=true;export default function(){};', {
              headers: {'content-type': 'application/javascript; charset=utf-8'},
            });
          }
        }
        let fp = join(dir, pathname === '/' ? 'index.html' : pathname.slice(1));
        if (existsSync(fp) && statSync(fp).isDirectory()) fp = join(fp, 'index.html');
        if (!existsSync(fp)) return new Response('not found', {status: 404});
        const ext = extname(fp);
        if (ext === '.html') {
          return new Response(instrumentColdActivation(readFileSync(fp, 'utf8')), {
            headers: {'content-type': 'text/html; charset=utf-8'},
          });
        }
        return new Response(readFileSync(fp), {
          headers: {'content-type': ext === '.js' ? 'application/javascript; charset=utf-8' : 'application/octet-stream'},
        });
      },
    });
    browser = await cdpBrowser();

    async function openPage(route) {
      const {targetId, sessionId} = await browser.page();
      const call = (m, p) => browser.cdp.send(m, p, sessionId);
      const evaluate = async (expression) => {
        const r = await call('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true});
        if (r.exceptionDetails) throw Error(JSON.stringify(r.exceptionDetails));
        return r.result.value;
      };
      await call('Page.enable');
      await call('Page.navigate', {url: server.url.origin + route});
      await new Promise((res) => setTimeout(res, 150));
      return {targetId, evaluate};
    }

    // 2A. In-memory lazy 0-RTT cold activation check on `/order`:
    // On the first gesture, only repeated rows need full keys for focus and scroll restoration.
    {
      regionRequests = [];
      const {targetId, evaluate} = await openPage('/order');
      try {
        const cold = await evaluate(`(() => {
          const tx = window.__TX;
          const postButtons = Array.from(document.querySelectorAll('button'));
          const postArticles = Array.from(document.querySelectorAll('article'));
          return {
            adoptCalls: tx.adoptCalls,
            adoptBails: tx.adoptBails,
            coldHits: tx.coldHits,
            viewCalls: tx.viewCalls,
            patchFresh: tx.patchFresh,
            attrLoops: tx.attrLoops,
            buttonsSame: tx.preButtons.length === postButtons.length && tx.preButtons.every((b, i) => b === postButtons[i]),
            articlesSame: tx.preArticles.length === postArticles.length && tx.preArticles.every((a, i) => a === postArticles[i]),
          };
        })()`);
        console.info('lazy cold /order:', cold);
        expect(regionRequests.length, 'cold /order fetches 0 region chunks').toBe(0);
        expect(cold.adoptCalls).toBe(0);
        expect(cold.adoptBails).toBe(0);
        expect(cold.viewCalls, 'lazy /order defers view() until first gesture').toBe(0);
        expect(cold.coldHits).toBe(0);
        expect(cold.patchFresh).toBe(0);
        expect(cold.attrLoops).toBe(0);
        expect(cold.buttonsSame).toBe(true);
        expect(cold.articlesSame).toBe(true);

        const woke = await evaluate(`(() => {
          const tx = window.__TX;
          const mo = new MutationObserver(() => {});
          mo.observe(document.body, {attributes: true, attributeFilter: ['data-k'], subtree: true});
          document.querySelector('button').dispatchEvent(new Event('pointerdown', {bubbles: true}));
          const writes = mo.takeRecords().map(record => record.target);
          mo.disconnect();
          const repeated = Array.from(document.body.querySelectorAll('*')).filter(n => n._k?.includes('['));
          const written = new Set(writes);
          const postButtons = Array.from(document.querySelectorAll('button'));
          const postArticles = Array.from(document.querySelectorAll('article'));
          return {
            coldHits: tx.coldHits,
            viewCalls: tx.viewCalls,
            patchFresh: tx.patchFresh,
            attrLoops: tx.attrLoops,
            dataKMuts: writes.length,
            repeated: repeated.length,
            fullKeys: repeated.every(n => written.has(n) && n.dataset.k === n._k),
            buttonsSame: tx.preButtons.length === postButtons.length && tx.preButtons.every((b, i) => b === postButtons[i]),
            articlesSame: tx.preArticles.length === postArticles.length && tx.preArticles.every((a, i) => a === postArticles[i]),
          };
        })()`);
        console.info('synchronous pointerdown wake /order:', woke);
        expect(regionRequests.length, 'in-memory wake /order fetches 0 region chunks').toBe(0);
        expect(woke.viewCalls).toBe(1);
        expect(woke.coldHits).toBeGreaterThan(0);
        expect(woke.patchFresh).toBe(0);
        expect(woke.attrLoops).toBe(0);
        expect(woke.repeated).toBeGreaterThan(0);
        expect(woke.dataKMuts, 'coldPatch writes each repeated key once and leaves static keys alone').toBe(woke.repeated);
        expect(woke.fullKeys).toBe(true);
        expect(woke.buttonsSame).toBe(true);
        expect(woke.articlesSame).toBe(true);
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // 2B. Cold-Dormant Wake-Up on `/` & `/catering`: 0 fetches on cold load, wakes cleanly on
    // typing + submit / button click while preserving SSR DOM identity and typed drafts!
    {
      regionRequests = [];
      const {targetId, evaluate} = await openPage('/');
      try {
        expect(regionRequests.length, 'cold / fetches 0 region chunks while dormant').toBe(0);
        const wakeRes = await evaluate(`(async () => {
          const preBtns = Array.from(document.querySelectorAll('button'));
          const preArts = Array.from(document.querySelectorAll('article'));
          let posted = null;
          const origFetch = window.fetch;
          window.fetch = async (url, opts) => {
            if (String(url).includes('/api/vip')) {
              posted = {url: String(url), method: opts?.method, body: opts?.body};
              return new Response(JSON.stringify({ok: true, message: 'VIP joined'}), {
                status: 200,
                headers: {'content-type': 'application/json'},
              });
            }
            return origFetch(url, opts);
          };
          const inp = document.querySelector('[data-testid="vip-input"]');
          inp.value = 'guest@storefront.example';
          inp.dispatchEvent(new Event('input', {bubbles: true}));
          document.querySelector('[data-testid="vip-submit"]').click();
          await new Promise((r) => setTimeout(r, 220));
          window.fetch = origFetch;
          const postBtns = Array.from(document.querySelectorAll('button'));
          const postArts = Array.from(document.querySelectorAll('article'));
          return {
            posted,
            status: document.querySelector('[data-testid="vip-status"]')?.textContent,
            buttonsSame: preBtns.length === postBtns.length && preBtns.every((b, i) => b === postBtns[i]),
            articlesSame: preArts.length === postArts.length && preArts.every((a, i) => a === postArts[i]),
          };
        })()`);
        console.info('wake / VIP form:', wakeRes, 'fetches:', regionRequests.map((r) => r.pathname));
        expect(regionRequests.length, 'waking / fetches only its boot module').toBe(1);
        expect(regionRequests[0].pathname).toBe('/' + homeBoot.path);
        expect(wakeRes.buttonsSame, 'waking / adopts SSR buttons in place').toBe(true);
        expect(wakeRes.articlesSame, 'waking / adopts SSR articles in place').toBe(true);
        expect(wakeRes.posted?.url).toBe('https://storefront.example/api/vip');
        expect(wakeRes.status).toBe('VIP joined');
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // 2C. Seeded W1 SRI tamper refusal on Cold-Dormant boot module: tampered regions/<boot>.js
    // MUST NOT execute, and clicking `<a href="/order">` asks for the document of /order.
    {
      tamperBoot = true;
      regionRequests = [];
      const {targetId, evaluate} = await openPage('/');
      try {
        await evaluate(`document.querySelector('[data-testid="nav-order"]').click()`);
        await new Promise((res) => setTimeout(res, 350));
        const res = await evaluate(`({tampered: !!window.__TAMPERED, path: location.pathname, cards: document.querySelectorAll('[data-testid="menu-card"]').length})`);
        console.info('tampered boot fallback:', res);
        expect(res.tampered, 'tampered boot module must never execute').toBe(false);
        expect(res.path, 'tampered boot falls back safely to full navigation').toBe('/order');
        expect(res.cards).toBe(16);
      } finally {
        tamperBoot = false;
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // 3. Cold-Dormant Wake-Up SPA navigation `/` -> `/order` + parallel route/nav fetch + hoisted mutation + modal!
    {
      regionRequests = [];
      const {targetId, evaluate} = await openPage('/');
      try {
        expect(regionRequests.length, 'cold / starts with 0 fetches').toBe(0);
        await evaluate(`window.__SAME_DOC='live';document.querySelector('[data-testid="nav-order"]').click()`);
        await new Promise((res) => setTimeout(res, 350));
        expect(regionRequests.length, 'boot + parallel (nav + order + home) fetched once').toBe(4);
        const navPhase = regionRequests.slice(1);
        const spreadMs = Math.max(...navPhase.map((r) => r.t)) - Math.min(...navPhase.map((r) => r.t));
        console.info('wake + parallel nav spread (ms):', spreadMs.toFixed(2), regionRequests.map((r) => r.pathname));
        expect(spreadMs, 'nav + dest + cold must fetch in parallel (< 25 ms under 40 ms server delay)').toBeLessThan(25);
        const navRes = await evaluate(`(() => {
          const cards = document.querySelectorAll('[data-testid="menu-card"]').length;
          document.querySelector('[data-testid="customize-btn"]')?.click();
          const modalTitle = document.querySelector('[data-testid="modal-title"]')?.textContent;
          document.querySelector('[data-testid="modal-add"]')?.click();
          const cartCount = document.querySelector('[data-testid="cart-count"]')?.textContent;
          return {sameDoc: window.__SAME_DOC, path: location.pathname, cards, modalTitle, cartCount};
        })()`);
        expect(navRes.sameDoc).toBe('live');
        expect(navRes.path).toBe('/order');
        expect(navRes.cards).toBe(16);
        expect(navRes.modalTitle).toBe('Whipped Ricotta');
        expect(navRes.cartCount).toBe('Items: 1');

        // Verify hoisted sibling mutation `postOrder` fires, decodes, and runs `afterOrder` after SPA nav!
        const mutRes = await evaluate(`(async () => {
          let posted = null;
          const origFetch = window.fetch;
          window.fetch = async (url, opts) => {
            if (String(url).includes('/api/order')) {
              posted = {url: String(url), method: opts?.method, body: opts?.body};
              return new Response(JSON.stringify({ok: true, message: 'Order confirmed'}), {
                status: 200,
                headers: {'content-type': 'application/json'},
              });
            }
            return origFetch(url, opts);
          };
          const nameInput = document.querySelector('[data-testid="checkout-name"]');
          nameInput.value = 'Pat';
          nameInput.dispatchEvent(new Event('input', {bubbles: true}));
          document.querySelector('[data-testid="checkout-submit"]')?.click();
          await new Promise((r) => setTimeout(r, 80));
          window.fetch = origFetch;
          return {
            posted,
            orderStatus: document.querySelector('[data-testid="order-status"]')?.textContent,
            cartCount: document.querySelector('[data-testid="cart-count"]')?.textContent,
          };
        })()`);
        expect(mutRes.posted?.url).toBe('https://storefront.example/api/order');
        expect(mutRes.posted?.method).toBe('POST');
        expect(mutRes.orderStatus).toBe('Order confirmed');
        expect(mutRes.cartCount).toBe('Items: 0');
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // Let navigation wake /order without a pointer or key event. Back must
    // restore the link even when the network is offline (LLP 1177.022 I2).
    {
      regionRequests = [];
      const {targetId, evaluate} = await openPage('/order');
      try {
        const home = `document.querySelector('[data-testid="nav-home"]')`;
        await evaluate(`window.__SAME_DOC='live'; ${home}.focus()`);
        expect(await evaluate('window.__TX.viewCalls')).toBe(0);
        await evaluate(`${home}.click(); ${home}.blur()`);
        await fixtureReady({evaluate}, 'Home', 'document.querySelector("[data-testid=home-page]")');
        expect(await evaluate('location.pathname')).toBe('/');
        expect(await evaluate('document.querySelectorAll("[data-testid=featured-card]").length')).toBe(3);

        offline = true;
        regionRequests = [];
        await evaluate('history.back()');
        await fixtureReady({evaluate}, 'Return to Order', 'document.querySelector("[data-testid=order-page]")');
        expect(await evaluate(`document.activeElement === ${home}`)).toBe(true);
        const backRes = await evaluate(`(() => {
          const header = !!document.querySelector('[data-testid="site-header"]');
          const banner = !!document.querySelector('[data-testid="order-banner"]');
          const footer = !!document.querySelector('[data-testid="site-footer"]');
          const cards = document.querySelectorAll('[data-testid="menu-card"]').length;
          document.querySelector('[data-testid="customize-btn"]')?.click();
          const modalTitle = document.querySelector('[data-testid="modal-title"]')?.textContent;
          return {sameDoc: window.__SAME_DOC, path: location.pathname, header, banner, footer, cards, modalTitle};
        })()`);
        console.info('Offline Back / -> /order:', backRes, 'fetches during Back:', regionRequests.length);
        expect(regionRequests.length, 'Offline Back must perform 0 network fetches (LLP 1177.022 I2)').toBe(0);
        expect(backRes.sameDoc).toBe('live');
        expect(backRes.path).toBe('/order');
        expect(backRes.header && backRes.banner && backRes.footer).toBe(true);
        expect(backRes.cards).toBe(16);
        expect(backRes.modalTitle).toBe('Whipped Ricotta');
      } finally {
        offline = false;
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(dir, {recursive: true, force: true});
  }
}, 120000);

test('Request/resource tx_split (control-free Home -> PDP + live resource + mutation + Back), fresh-mount patch (SVG + disabled + dataset.k), and intrinsic <img> CSS geometry preservation', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-tx-browser-'));
  let browser, server;
  try {
    const child = Bun.spawn(
      ['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'tx_split_adoption', 'build_tx_split_browser_fixtures', '--', '--nocapture'],
      {cwd: root, env: {...process.env, CARGO_INCREMENTAL: '0', EXACT_TX_BROWSER_OUT: dir}, stdout: 'pipe', stderr: 'inherit'},
    );
    const out = await new Response(child.stdout).text();
    expect(await child.exited, out).toBe(0);

    const shopDir = join(dir, 'shop');
    const boardDir = join(dir, 'board');
    const imgsDir = join(dir, 'imgs');
    const shopRoutes = JSON.parse(readFileSync(join(shopDir, 'routes.json'), 'utf8'));

    let currentRoot = shopDir;
    let gate, held = [], missing;
    server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      async fetch(req) {
        await gate;
        const pathname = decodeURI(new URL(req.url).pathname);
        let fp = join(currentRoot, pathname === '/' ? 'index.html' : pathname.slice(1));
        if (existsSync(fp) && statSync(fp).isDirectory()) fp = join(fp, 'index.html');
        if (!existsSync(fp) && currentRoot === shopDir) {
          const headEntry = shopRoutes.find((r) => r.url === pathname && r.document);
          if (headEntry) fp = join(shopDir, headEntry.document);
          else if (pathname.startsWith('/products/')) {
            const pat = shopRoutes.find((r) => r.pattern === '/products/:handle');
            if (pat) fp = join(shopDir, pat.document);
          }
        }
        if (!existsSync(fp)) return new Response('not found', {status: 404});
        const ext = extname(fp);
        const type =
          ext === '.html' ? 'text/html; charset=utf-8'
          : ext === '.js' ? 'application/javascript; charset=utf-8'
          : ext === '.png' ? 'image/png'
          : 'application/octet-stream';
        const body = readFileSync(fp);
        if (missing && ext === '.js') {
          // A page that keeps asking gets no more answers, so the test can still read it.
          if (missing.push(pathname) > 10) await Promise.withResolvers().promise;
          return new Response('not found', {status: 404});
        }
        const wait = ext === '.js' && held.find(({text}) => body.includes(text));
        if (wait) {
          wait.asked = true;
          await wait.promise;
        }
        return new Response(body, {headers: {'content-type': type}});
      },
    });
    browser = await cdpBrowser();

    async function openPage(route, mockShopApi = false) {
      const {targetId, sessionId} = await browser.page();
      const call = (m, p) => browser.cdp.send(m, p, sessionId);
      const evaluate = async (expression) => {
        const r = await call('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true});
        if (r.exceptionDetails) throw Error(JSON.stringify(r.exceptionDetails));
        return r.result.value;
      };
      await call('Page.enable');
      if (mockShopApi) {
        await call('Page.addScriptToEvaluateOnNewDocument', {
          source: `(() => {
            window.__API = {get: 0, posts: []};
            window.__REMOVED_MARKDOWN = [];
            new MutationObserver((records) => {
              for (const {removedNodes} of records) for (const node of removedNodes) {
                const markdown = '[data-k^="m"]';
                if (node.matches?.(markdown) || node.querySelector?.(markdown)) window.__REMOVED_MARKDOWN.push(node.dataset.k);
              }
            }).observe(document, {childList: true, subtree: true});
            const orig = window.fetch.bind(window);
            window.fetch = async (url, opts) => {
              const s = String(url);
              if (s === 'https://shop.example/api/cart/add' && opts?.method === 'POST') {
                const body = JSON.parse(opts.body || '{}');
                window.__API.posts.push(body);
                return new Response(JSON.stringify({qty: 2 + window.__API.posts.length, lastNote: body.note || ''}), {
                  status: 200,
                  headers: {'content-type': 'application/json'},
                });
              }
              if (s === 'https://shop.example/api/cart') {
                window.__API.get++;
                return new Response(JSON.stringify({qty: 2, lastNote: ''}), {
                  status: 200,
                  headers: {'content-type': 'application/json'},
                });
              }
              return orig(url, opts);
            };
          })();`,
        });
      }
      await call('Page.navigate', {url: server.url.origin + route});
      if (mockShopApi) {
        await fixtureReady({evaluate}, 'Shop cart', `document.querySelector('[data-testid="cart-badge"]')?.textContent === 'Bag (2)'`);
      } else {
        await fixtureReady({evaluate}, route, `location.pathname + location.search === '${route}' && document.readyState === 'complete'`);
      }
      return {targetId, evaluate};
    }

    // The opening page has only a fixed range. The next page needs a distinct
    // row for each occurrence of a key, including after a reorder.
    currentRoot = join(dir, 'lists');
    {
      const {targetId, evaluate} = await openPage('/second');
      try {
        await evaluate("window.sameDocument = true; document.querySelector('a').click()");
        await fixtureReady({evaluate}, 'Three rows', "document.querySelectorAll('input').length === 3");
        expect(await evaluate(`(() => {
          const fields = () => [...document.querySelectorAll('input')];
          const before = fields();
          before.forEach((field, i) => { field.value = 'draft' + i; });
          const second = before[1];
          second.focus();
          second.setSelectionRange(1, 4);
          document.querySelector('button').click();
          return {
            sameDocument: window.sameDocument,
            focused: document.activeElement === second,
            selection: [second.selectionStart, second.selectionEnd],
            rows: fields().map(field => [before.indexOf(field), field.value]),
          };
        })()`)).toEqual({
          sameDocument: true,
          focused: true,
          selection: [1, 4],
          rows: [[2, 'draft2'], [0, 'draft0'], [1, 'draft1']],
        });
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // 1. Control-free cold Home -> SPA nav to /products/item-1 (live resource + controlled input + POST) -> /products/item-2 -> Back!
    currentRoot = shopDir;
    {
      const {targetId, evaluate} = await openPage('/', true);
      try {
        const home = await evaluate(`({heading: document.querySelector('[data-testid="home-heading"]')?.textContent, badge: document.querySelector('[data-testid="cart-badge"]')?.textContent})`);
        expect(home.heading).toBe('Storefront Home');
        expect(home.badge).toBe('Bag (2)');

        await evaluate(`window.__SAME='ok';document.querySelector('[data-testid="go-item-1"]').click()`);
        await new Promise((res) => setTimeout(res, 250));
        const pdp1 = await evaluate(`(() => {
          const inp = document.querySelector('[data-testid="pdp-note"]');
          inp.value = 'Wrap nicely';
          inp.dispatchEvent(new Event('input', {bubbles: true}));
          document.querySelector('[data-testid="add-btn"]').click();
          return {
            same: window.__SAME,
            path: location.pathname,
            title: document.querySelector('[data-testid="pdp-title"]')?.textContent,
            inputVal: inp.value,
          };
        })()`);
        await new Promise((res) => setTimeout(res, 150));
        const afterAdd = await evaluate(`({
          badge: document.querySelector('[data-testid="cart-badge"]')?.textContent,
          lastNote: document.querySelector('[data-testid="last-note"]')?.textContent,
          api: window.__API,
        })`);
        console.info('Home -> PDP:', pdp1, afterAdd);
        expect(pdp1.same).toBe('ok');
        expect(pdp1.path).toBe('/products/item-1');
        expect(pdp1.title).toBe('Jacket 1');
        expect(pdp1.inputVal).toBe('Wrap nicely');
        expect(afterAdd.api.get).toBeGreaterThanOrEqual(1);
        expect(afterAdd.api.posts).toEqual([{handle: 'item-1', note: 'Wrap nicely'}]);
        expect(afterAdd.badge).toBe('Bag (3)');
        expect(afterAdd.lastNote).toBe('Wrap nicely');

        // Navigate PDP -> PDP (/products/item-2) -> history.back() -> /products/item-1
        await evaluate(`document.querySelector('[data-testid="go-item-2"]').click()`);
        await new Promise((res) => setTimeout(res, 150));
        expect(await evaluate(`document.querySelector('[data-testid="pdp-title"]')?.textContent`)).toBe('Jacket 2');
        await evaluate(`history.back()`);
        await new Promise((res) => setTimeout(res, 150));
        expect(await evaluate(`({path: location.pathname, title: document.querySelector('[data-testid="pdp-title"]')?.textContent})`)).toEqual({
          path: '/products/item-1',
          title: 'Jacket 1',
        });
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // Exercise both the writer that starts without a symbol and the one that adopts it.
    for (const route of ['/', '/catalog']) {
      const {targetId, evaluate} = await openPage(route, true);
      try {
        const checkCatalog = async () => {
          await fixtureReady({evaluate}, 'Catalog', `location.pathname === '/catalog' && !!document.querySelector('[data-testid="sort-btn"]')`);
          const icon = await evaluate(`(() => {
            const svg = document.querySelector('[aria-label="Refresh"]');
            const path = svg?.querySelector('path');
            return {svg: svg instanceof SVGSVGElement, artwork: path instanceof SVGPathElement && path.getTotalLength() > 0};
          })()`);
          expect(icon, route).toEqual({svg: true, artwork: true});
        };
        const checkHome = async () => {
          await fixtureReady({evaluate}, 'Home', `location.pathname === '/' && !!document.querySelector('[data-testid="home-heading"]')`);
          expect(await evaluate("document.querySelector('[aria-label=Refresh]')")).toBeNull();
        };
        await evaluate('window.initialDocument = document; true');
        if (route === '/catalog') {
          await checkCatalog();
          await evaluate(`document.querySelector('[data-testid="nav-home"]').click()`);
          await checkHome();
        }
        await evaluate(`document.querySelector('[data-testid="nav-catalog"]').click()`);
        await checkCatalog();
        await evaluate('history.back()');
        await checkHome();
        await evaluate('history.forward()');
        await checkCatalog();
        expect(await evaluate('window.initialDocument === document')).toBe(true);
        await evaluate('location.reload()');
        await fixtureReady({evaluate}, 'reloaded cart', `!window.initialDocument && document.querySelector('[data-testid="cart-badge"]')?.textContent === 'Bag (2)'`);
        await checkCatalog();
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // Back restores the box while the interrupted link still waits for its template. The late
    // reply must not reset it.
    {
      const {targetId, evaluate} = await openPage('/', true);
      const catalog = {text: 'Full Catalog Route', ...Promise.withResolvers()};
      held = [catalog];
      try {
        const box = `document.querySelector('[data-testid="home-box"]')`;
        await evaluate(`${box}.scrollTop = 600; document.querySelector('[data-testid="nav-catalog"]').click()`);
        await fixtureReady({evaluate: () => catalog.asked}, 'Held template', 'asked');
        await evaluate('history.back()');
        await fixtureReady({evaluate}, 'Return to the box', `location.pathname === '/' && ${box}.scrollTop === 600`);
        catalog.resolve();
        // Forward waits for the same template, so the interrupted link's handler has ended by then.
        await evaluate('history.forward()');
        await fixtureReady({evaluate}, 'Forward to the template', `document.querySelector('[data-testid="sort-btn"]')`);
        await evaluate('history.back()');
        await fixtureReady({evaluate}, 'Back to the box', `${box}?.scrollTop === 600`);
      } finally {
        held = [];
        catalog.resolve();
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // The interrupted link's template arrives while the next link still waits for its own.
    // The next link adds one entry.
    {
      const {targetId, evaluate} = await openPage('/', true);
      const [catalog, product] = held = ['Full Catalog Route', 'go-item-2'].map((text) => ({text, ...Promise.withResolvers()}));
      try {
        // The loader revokes a template's URL once the template has run.
        await evaluate(`self.loaded = 0;
          const revoke = URL.revokeObjectURL;
          URL.revokeObjectURL = (url) => {revoke.call(URL, url); self.loaded++;};
          for (const id of ['nav-catalog', 'go-item-1']) document.querySelector(\`[data-testid="\${id}"]\`).click()`);
        await fixtureReady({evaluate: () => catalog.asked && product.asked}, 'Both templates', 'asked');
        catalog.resolve();
        await fixtureReady({evaluate}, 'The interrupted template', 'self.loaded === 1');
        product.resolve();
        await fixtureReady({evaluate}, 'The next link', `document.querySelector('[data-testid="pdp-title"]')`);
        expect(await evaluate('navigation.entries().map((entry) => new URL(entry.url).pathname)')).toEqual(['/', '/catalog', '/products/item-1']);
      } finally {
        held = [];
        catalog.resolve();
        product.resolve();
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // 1B. Direct cold load on head/*.html (/products/item-1) -> live resource + SPA nav to Home!
    {
      const {targetId, evaluate} = await openPage('/products/item-1', true);
      try {
        await new Promise((res) => setTimeout(res, 150));
        const coldPdp = await evaluate(`({
          title: document.querySelector('[data-testid="pdp-title"]')?.textContent,
          badge: document.querySelector('[data-testid="cart-badge"]')?.textContent,
        })`);
        expect(coldPdp.title).toBe('Jacket 1');
        expect(coldPdp.badge).toBe('Bag (2)');
        await evaluate(`window.__COLD='ok';document.querySelector('[data-testid="nav-home"]').click()`);
        await new Promise((res) => setTimeout(res, 200));
        expect(await evaluate(`({same: window.__COLD, path: location.pathname, heading: document.querySelector('[data-testid="home-heading"]')?.textContent})`)).toEqual({
          same: 'ok',
          path: '/',
          heading: 'Storefront Home',
        });
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // 1C. A product without its own document loads the shared one, which keeps the Markdown of each row,
    // also where a component shows its children in rows.
    {
      const {targetId, evaluate} = await openPage('/products/item-12', true);
      try {
        await fixtureReady({evaluate}, 'shared product', `document.querySelector('[data-testid="pdp-title"]')?.textContent === 'Jacket 12'`);
        expect(await evaluate(`({
          text: [...document.querySelectorAll('[data-k^="m"]')].map((node) => node.textContent),
          removed: window.__REMOVED_MARKDOWN,
        })`)).toEqual({
          text: ['Free', ' for members', 'Free', ' for members', ...Array(4).fill(['Ask', ' us']).flat()],
          removed: [],
        });
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // 2. Single-loop fresh-mount patch (0 -> 100 -> filter -> 0 -> 100), SVG namespace, disabled=false, dataset.k!
    currentRoot = boardDir;
    {
      const {targetId, evaluate} = await openPage('/');
      try {
        const res = await evaluate(`(() => {
          document.querySelector('[data-testid="expand-100"]').click();
          const list = document.querySelector('[data-testid="row-list"]');
          const rows = Array.from(list.children);
          const svgNs = rows[0].querySelector('circle')?.namespaceURI;
          const b0 = document.querySelector('[data-testid="btn-t0"]');
          const b1 = document.querySelector('[data-testid="btn-t1"]');
          const allHaveK = rows.every((el) => typeof el.dataset.k === 'string' && el.dataset.k.length > 0);
          document.querySelector('[data-testid="clear-rows"]').click();
          const afterClear = list.children.length;
          document.querySelector('[data-testid="expand-100"]').click();
          const afterReexpand = list.children.length;
          return {
            count: rows.length,
            svgNs,
            b0HasDisabled: b0.hasAttribute('disabled'),
            b1Disabled: b1.disabled,
            allHaveK,
            afterClear,
            afterReexpand,
          };
        })()`);
        console.info('fresh-mount patch:', res);
        expect(res.count).toBe(100);
        expect(res.svgNs).toBe('http://www.w3.org/2000/svg');
        expect(res.b0HasDisabled, 'disabled=false must never set disabled="null"').toBe(false);
        expect(res.b1Disabled).toBe(true);
        expect(res.allHaveK, 'fresh mount must preserve node.dataset.k').toBe(true);
        expect(res.afterClear).toBe(0);
        expect(res.afterReexpand).toBe(100);
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // 3. Intrinsic <img> width/height + single-axis auto CSS preserves exact rendered geometry!
    currentRoot = imgsDir;
    {
      const {targetId, evaluate} = await openPage('/');
      try {
        const geo = await evaluate(`(() => {
          const box = (id) => {
            const el = document.querySelector('[data-testid="' + id + '"]');
            const r = el.getBoundingClientRect();
            return {
              w: Math.round(r.width),
              h: Math.round(r.height),
              attrW: el.getAttribute('width'),
              attrH: el.getAttribute('height'),
            };
          };
          return {
            sq: box('img-sq'),
            fluid: box('img-fluid'),
            fixedW: box('img-w'),
            fixedH: box('img-h'),
            both: box('img-both'),
          };
        })()`);
        console.info('<img> geometry:', geo);
        for (const key of ['sq', 'fluid', 'fixedW', 'fixedH', 'both']) {
          expect(geo[key].attrW).toBe('120');
          expect(geo[key].attrH).toBe('80');
        }
        expect(geo.sq.w).toBe(300);
        expect(geo.sq.h).toBe(300);
        expect(geo.fluid.w).toBe(300);
        expect(geo.fluid.h).toBe(200);
        expect(geo.fixedW.w).toBe(96);
        expect(geo.fixedW.h).toBe(64);
        expect(geo.fixedH.w).toBe(72);
        expect(geo.fixedH.h).toBe(48);
        expect(geo.both.w).toBe(200);
        expect(geo.both.h).toBe(100);
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // 4. A page follows a string that another page's rows leave to their leaves.
    for (const app of ['columns', 'grouped', 'shared']) for (const start of ['/second', '/']) {
      currentRoot = join(dir, app);
      const {targetId, evaluate} = await openPage(start);
      try {
        const page = {evaluate};
        const words = `[...document.querySelectorAll('[data-testid="word"]')].map((e) => e.textContent)`;
        if (start === '/') await evaluate(`document.querySelector('[data-testid="second"]').click()`);
        await fixtureReady(page, `${app} from ${start}`, `!!document.querySelector('[data-testid="opened"]')`);
        for (const word of ['ab', 'abb']) {
          await evaluate(`document.querySelector('[data-testid="next"]').click()`);
          // The first press can load the script of the page.
          const shown = JSON.stringify(app === 'columns' ? [word, word] : [word]);
          await fixtureReady(page, `${app} from ${start} with ${word}`, `JSON.stringify(${words}) === '${shown}'`);
        }
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // Skipping Home on Back creates a new visit for A. Its box has a new row key.
    // From /%61, Back also writes the address again, as /a.
    currentRoot = join(dir, 'visits');
    for (const address of ['/a', '/%61']) {
      const {targetId, evaluate} = await openPage(address);
      try {
        const box = `document.querySelector('[data-testid="box-a"]')`;
        for (const top of [600, 477]) {
          await evaluate(`window.sameDocument = true; ${box}.scrollTop = ${top}`);
          const key = await evaluate(`${box}.dataset.k`);
          await evaluate(`document.querySelector('a[href="/"]').focus({preventScroll: true});
            document.querySelector('a[href="/"]').click()`);
          await fixtureReady({evaluate}, 'Home', "document.getElementById('home')");
          await evaluate(`document.querySelector('a[href="/b"]').click()`);
          await fixtureReady({evaluate}, 'B', "document.getElementById('b')");
          await evaluate('history.go(-2)');
          await fixtureReady({evaluate}, 'Return to A', `location.pathname === '/a' && ${box}?.scrollTop === ${top}`);
          expect(await evaluate('!!window.sameDocument')).toBe(true);
          expect(await evaluate(`${box}.dataset.k`)).not.toBe(key);
          expect(await evaluate('document.activeElement.id')).toBe('a');
          if (top === 600) {
            await evaluate('location.reload()');
            await fixtureReady({evaluate}, 'Reload A', "!window.sameDocument && document.readyState === 'complete'");
          }
        }
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // Forward to an interrupted link keeps the tab that the link left, not the opening one.
    {
      const {targetId, evaluate} = await openPage('/away');
      const [b] = held = [{text: 'id:"b"', ...Promise.withResolvers()}];
      try {
        await evaluate(`document.querySelector('a[href="/"]').click()`);
        await fixtureReady({evaluate}, 'Home', "document.getElementById('home')");
        await evaluate(`document.querySelector('a[href="/b"]').click()`);
        await fixtureReady({evaluate: () => b.asked}, 'The template of B', 'asked');
        await evaluate('history.back()');
        await fixtureReady({evaluate}, 'Back to Home', "location.pathname === '/'");
        b.resolve();
        await evaluate('history.forward()');
        await fixtureReady({evaluate}, 'Forward to B', "document.getElementById('b')");
        expect(await evaluate('navigation.currentEntry.getState().router.tab')).toBe('home');
      } finally {
        held = [];
        b.resolve();
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // Without its router, a page asks for the document of the link once instead of retrying.
    for (const awake of [false, true]) {
      const {targetId, evaluate} = await openPage('/a');
      try {
        if (awake) await evaluate("document.body.dispatchEvent(new PointerEvent('pointerdown', {bubbles: true}))");
        await evaluate('window.sameDocument = true');
        missing = [];
        await evaluate(`document.querySelector('a[href="/b"]').click()`);
        await fixtureReady({evaluate}, 'The document of B', "!window.sameDocument && document.getElementById('b')");
        expect(await evaluate('location.pathname + navigation.currentEntry.index')).toBe('/b1');
        expect(new Set(missing).size).toBe(missing.length);
      } finally {
        missing = undefined;
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // An interrupted link to the opening address is another visit, in the tab that it left.
    {
      const {targetId, evaluate} = await openPage('/a');
      try {
        await evaluate(`document.querySelector('a[href="/"]').click()`);
        await fixtureReady({evaluate}, 'Home', "document.getElementById('home')");
        const away = "navigation.currentEntry.getState()?.router?.tab === 'away'";
        await evaluate("navigation.navigate('/away'); 0");
        await fixtureReady({evaluate}, 'Away', away);
        await evaluate(`for (const url of ['/a', '/away']) navigation.navigate(url).finished.catch(() => {});
          navigation.transition.finished.then(() => { window.settled = true; }); 0`);
        await fixtureReady({evaluate}, 'Away again', 'window.settled');
        await evaluate('history.back()');
        await fixtureReady({evaluate}, 'The second A', "document.getElementById('a')");
        expect(await evaluate('navigation.currentEntry.getState().router.tab')).toBe('away');
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // The address that a page opened at can hold a parameter that no link may have.
    {
      const {targetId, evaluate} = await openPage('/a?_gl=abc');
      try {
        await evaluate(`window.sameDocument = true; document.querySelector('a[href="/b"]').click()`);
        await fixtureReady({evaluate}, 'B', "document.getElementById('b')");
        await evaluate('history.back()');
        await fixtureReady({evaluate}, 'Return to A', "document.getElementById('a')");
        expect(await evaluate('window.sameDocument && location.search')).toBe('?_gl=abc');
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // A link that replaces the entry leaves no place behind. It can be the first one, or follow
    // a return that came before the router. Another link can leave the new page before it shows.
    currentRoot = join(dir, 'boxes');
    for (const [returned, shown] of [[false, true], [false, false], [true, true], [true, false]]) {
      const {targetId, evaluate} = await openPage('/');
      try {
        const node = `document.querySelector('[data-testid="home"]')`;
        const link = "document.querySelector('a').click()";
        let arrive;
        gate = new Promise(resolve => { arrive = resolve; });
        await evaluate(`window.sameDocument = true; ${node}.scrollTop = 600`);
        if (returned) {
          await evaluate(`${link}; history.back()`);
          await fixtureReady({evaluate}, 'Return to Home', 'navigation.entries().length === 2 && navigation.currentEntry.index === 0');
        }
        await evaluate(`navigation.navigate('/', {history: 'replace'}).finished.then(() => { window.replaced = true; }, () => {});
          if (!${shown}) ${link}; 0`);
        arrive();
        if (shown) {
          await fixtureReady({evaluate}, 'Home in its own place', 'window.replaced');
          await evaluate(`${node}.scrollTop = 300; ${link}`);
        }
        await fixtureReady({evaluate}, 'Home to the form', `location.pathname === '/secret' && !${node}`);
        await evaluate('history.back()');
        await fixtureReady({evaluate}, 'Back to Home', `location.pathname === '/' && !!${node}`);
        // The router places the boxes in the frame after it shows the page.
        const top = await evaluate(`new Promise(requestAnimationFrame).then(() => ${node}.scrollTop)`);
        expect(top).toBe(shown ? 300 : 0);
        expect(await evaluate('!!window.sameDocument')).toBe(true);
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // A second click on the same URL can replace the first entry. Use two destinations
    // so Back has to show the interrupted route before restoring the source.
    for (const [from, box, to] of [['/', 'home', '/secret'], ['/secret', 'b', '/']]) {
      const {targetId, evaluate} = await openPage(from);
      try {
        const node = `document.querySelector('[data-testid="${box}"]')`;
        const first = `document.querySelector('[data-testid="a"]')`;
        for (const [top, links] of [[600, 1], [300, 2]]) {
          const index = await evaluate('navigation.currentEntry.index');
          // On the second visit to the form, wake the page before the router arrives.
          if (links === 2 && from === '/secret') {
            await evaluate("document.querySelector('input').dispatchEvent(new Event('input', {bubbles: true}))");
            await fixtureReady({evaluate}, 'Form activation', "document.querySelector('input').dataset.k");
          }
          await evaluate(`window.sameDocument = true; ${node}.scrollTop = ${top};
            if (${first}) ${first}.scrollTop = ${top - 100};
            // The table of published pages does not list the escaped address.
            const other = document.querySelector('a[href="/other"]');
            if (location.pathname === '/secret') other.href = '/%6fther';
            if (${links} === 2) {
              other.focus({preventScroll: true});
              other.click();
              document.querySelector('a').focus({preventScroll: true});
            }
            document.querySelector('a').click()`);
          await fixtureReady({evaluate}, `${from} to ${to}`, `location.pathname === '${to}' && !${node}`);
          expect(await evaluate('navigation.currentEntry.index'), from).toBe(index + links);
          if (links === 2) {
            await evaluate('history.back()');
            await fixtureReady({evaluate}, 'Interrupted link', "location.pathname === '/other' && document.getElementById('other')");
          }
          await evaluate('history.back()');
          const restored = `location.pathname === '${from}' && ${node}?.scrollTop === ${top}`;
          await fixtureReady({evaluate}, `Back to ${from}`, restored);
          if (links === 2) expect(await evaluate('document.activeElement.getAttribute("href")')).toBe('/other');
          if (from === '/secret') expect(await evaluate(`${first}.scrollTop`)).toBe(top - 100);
          expect(await evaluate('!!window.sameDocument')).toBe(true);
          expect(await evaluate('navigation.currentEntry.getState().scroll.nodes.length')).toBe(from === '/' ? 3 : 0);
          if (links === 1) {
            await evaluate('history.forward()');
            await fixtureReady({evaluate}, `Forward to ${to}`, `location.pathname === '${to}' && !${node}`);
            await evaluate('history.back()');
            await fixtureReady({evaluate}, `Return to ${from}`, restored);
            await evaluate('location.reload()');
            await fixtureReady({evaluate}, `${from} again`, `!window.sameDocument && document.readyState === 'complete'`);
          }
        }
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // The first departure after reload takes precedence over the previous document's focus.
    {
      const {targetId, evaluate} = await openPage('/');
      try {
        const follow = async (href) => {
          const link = `document.querySelector('a[href="${href}"]')`;
          await evaluate(`${link}.focus(); ${link}.click()`);
          const shown = href === '/secret' ? "document.querySelector('input')" : "document.getElementById('other')";
          await fixtureReady({evaluate}, `Follow ${href}`, `location.pathname === '${href}' && ${shown}`);
        };
        const back = async (path, href) => {
          await evaluate('history.back()');
          await fixtureReady({evaluate}, `Back to ${path}`, `location.pathname === '${path}' && document.querySelector('a[href="${href}"]')`);
          expect(await evaluate('document.activeElement.getAttribute("href")')).toBe(href);
        };
        await follow('/secret');
        await follow('/other');
        await back('/secret', '/other');
        await back('/', '/secret');
        expect(await evaluate('navigation.currentEntry.getState().focus')).toBeUndefined();
        await follow('/other');
        await back('/', '/other');
        expect(await evaluate('navigation.currentEntry.getState().focus.length')).toBeGreaterThan(0);
        await evaluate('window.sameDocument = true; location.reload()');
        await fixtureReady({evaluate}, 'Reload Home', "!window.sameDocument && document.readyState === 'complete'");
        await follow('/secret');
        await back('/', '/secret');
        await follow('/other');
        await back('/', '/other');
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // An action can decline the link. The page that stays keeps the place of its boxes.
    // Boxes in a component compiled once return to theirs, and its text follows the state.
    {
      const {targetId, evaluate} = await openPage('/');
      const boxes = ['home', 'pane-a', 'pane-b'].map((id) => `document.querySelector('[data-testid="${id}"]')`);
      const places = `JSON.stringify([${boxes.map((box) => `${box}?.scrollTop`)}])`;
      try {
        await evaluate(`document.querySelector('[data-testid="count"]').click()`);
        await fixtureReady({evaluate}, 'Counted panes', `${boxes[1]}.innerText.startsWith('Total 1') && ${boxes[2]}.innerText.startsWith('Total 1')`);
        await evaluate(`${boxes.map((box, i) => `${box}.scrollTop = ${[600, 300, 200][i]}`).join(';')};
          const owner = document.querySelector('[data-route-navigate]'), follow = owner._navigateRun;
          owner._navigateRun = () => {owner._navigateRun = follow;};
          navigation.navigate('/other').finished.then(() => {self.declined = true;})`);
        await fixtureReady({evaluate}, 'Declined link', 'self.declined');
        await evaluate('new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))).then(() => {})');
        expect(await evaluate(places)).toBe('[600,300,200]');
        await evaluate(`document.querySelector('a[href="/secret"]').click()`);
        await fixtureReady({evaluate}, 'Accepted link', `!${boxes[0]}`);
        await evaluate('history.go(-2)');
        await fixtureReady({evaluate}, 'Return to the panes', `${places} === '[600,300,200]'`);
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // The second return finds the places that the page Back showed was left with.
    currentRoot = join(dir, 'panes');
    {
      const {targetId, evaluate} = await openPage('/');
      const boxes = ['a', 'b'].map((id) => `document.querySelector('[data-testid="pane-${id}"]')`);
      const places = `JSON.stringify([${boxes.map((box) => `${box}?.scrollTop`)}])`;
      try {
        for (const [a, b] of [[300, 200], [150, 250]]) {
          await evaluate(`${boxes[0]}.scrollTop = ${a}; ${boxes[1]}.scrollTop = ${b}; document.querySelector('a').click()`);
          await fixtureReady({evaluate}, 'Home to Other', "document.getElementById('other')");
          await evaluate('history.back()');
          await fixtureReady({evaluate}, 'Return to the panes', `${places} === '[${a},${b}]'`);
        }
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // A replacement keeps the entry's key. Back finds the place of the page that took it over.
    currentRoot = join(dir, 'boxes');
    {
      const {targetId, evaluate} = await openPage('/');
      try {
        const box = `document.querySelector('[data-testid="a"]')`;
        await evaluate(`document.querySelector('[data-testid="home"]').scrollTop = 600;
          navigation.navigate('/secret', {history: 'replace'}).finished.then(() => {})`);
        await fixtureReady({evaluate}, 'Replaced page', `!!${box}`);
        await evaluate(`${box}.scrollTop = 100; document.querySelector('a[href="/other"]').click()`);
        await fixtureReady({evaluate}, 'After the replaced page', "document.getElementById('other')");
        await evaluate('history.back()');
        await fixtureReady({evaluate}, 'Return to the replaced page', `${box}?.scrollTop === 100`);
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    currentRoot = join(dir, 'pages');
    // The cart rows keep this page's script inline. Both links in the static
    // column have the same site key in the markup and the same destination.
    {
      const {targetId, evaluate} = await openPage('/second');
      try {
        await evaluate(`const link = document.querySelectorAll('a[href="/"]')[1];
          link.focus();
          link.click()`);
        await fixtureReady({evaluate}, 'Start over', "document.getElementById('home')");
        await evaluate('history.back()');
        await fixtureReady({evaluate}, 'Back to the cart', "document.getElementById('second')");
        expect(await evaluate('document.activeElement.textContent')).toBe('Start over');
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }

    // The address of a campaign has a parameter that the app does not declare.
    for (const [href, target] of [['/second', 'document.documentElement'], ['/second#end', "document.getElementById('end')"]]) {
      const {targetId, evaluate} = await openPage('/?campaign=mail');
      try {
        // Focus can move while the router loads. Back belongs to the link that started the load.
        await evaluate(`scrollTo(0, 328);
          const link = document.querySelector('a[href="${href}"]');
          link.focus({preventScroll: true});
          link.click();
          document.querySelector('a:not([href="${href}"])').focus({preventScroll: true})`);
        await fixtureReady({evaluate}, href, `document.getElementById('second') && Math.abs(${target}.getBoundingClientRect().top) < 1`);
        expect(await evaluate(`document.querySelector('[data-testid="shared"]').innerText`)).toBe('One\nTwo');
        // The page returns with another link before the block of the one that left it.
        await evaluate(`document.querySelector('[data-testid="add"]').click(); history.back()`);
        await fixtureReady({evaluate}, `Back from ${href}`, "location.pathname === '/' && document.getElementById('home')");
        expect(await evaluate('document.querySelector("a").getAttribute("href")')).toBe('/second#cart');
        expect(await evaluate('document.activeElement.getAttribute("href")')).toBe(href);
        // Back shows the first visit again, and adds none.
        expect(await evaluate('JSON.stringify(navigation.currentEntry.getState().router.stack.map((visit) => visit[2]))')).toBe('["/?campaign=mail"]');
        expect(await evaluate('location.search')).toBe('?campaign=mail');
      } finally {
        await browser.cdp.send('Target.closeTarget', {targetId});
      }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(dir, {recursive: true, force: true});
  }
}, 120000);
