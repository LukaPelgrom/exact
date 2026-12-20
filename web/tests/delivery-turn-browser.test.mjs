import {afterAll, beforeAll, describe, expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {registerMountTests} from './delivery-mount-probe.mjs';
import {fixtureReady} from './support/browser.mjs';
import {routeScripts} from './support/route-scripts.mjs';
import {functionEntries, installProbes, readCounts} from './turn-journey-probe.mjs';
import './delivery-startup-browser.mjs';

const modes = ['release', 'development'];
const sizes = [0, 8, 64];
const replyURL = 'https://delivery.example/reply';
const frames = 'new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))';
const get = id => `document.querySelector('[data-testid="${id}"]')`;
const bar = Bun.TOML.parse(readFileSync(new URL('../../apps/web-fixture/bar.toml', import.meta.url), 'utf8'));
const profile = bar.profiles.mobile_lab;
let browser, output, temp;

async function withDeliveryPage(directory, run, mutate) {
  const root = join(output, directory), scripts = routeScripts();
  const server = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path.startsWith('/regions/')) return scripts.region(root, path);
    const file = Bun.file(join(root, path, 'index.html'));
    if (!await file.exists()) return new Response(null, {status: 404});
    const html = scripts.edit(root, await file.text(), mutate);
    if (path === '/') page.scriptURL = new URL(scripts.reference(html)?.path ?? path, url).href;
    return new Response(html, {headers: {'cache-control': 'no-store', 'content-type': 'text/html; charset=utf-8'}});
  }});
  const {targetId, sessionId} = await browser.page();
  const call = (method, params = {}) => browser.cdp.send(method, params, sessionId);
  const url = server.url.href;
  const requests = [];
  const listener = message => {
    if (message.sessionId === sessionId && message.method === 'Fetch.requestPaused') {
      requests.push(message.params);
    }
  };
  browser.cdp.listeners.push(listener);
  const page = {browser, sessionId, url, call, async evaluate(expression) {
    const response = await call('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true});
    if (response.exceptionDetails) throw Error(response.exceptionDetails.exception?.description ?? response.exceptionDetails.text);
    return response.result.value;
  }, async load() {
    await call('Page.navigate', {url});
    await fixtureReady(page, 'delivery fixture', `!!${get('previous')}?.onclick`);
  }};
  const held = async (key = '', occurrence = 0) => {
    const matching = () => requests.filter(request => request.request.url === replyURL + key);
    await fixtureReady({evaluate: () => matching().length > occurrence}, 'held request ' + key, '');
    return matching()[occurrence].requestId;
  };
  const reply = (requestId, value, responseCode = 200) => call('Fetch.fulfillRequest', {
    requestId, responseCode, body: btoa(JSON.stringify({value})),
    responseHeaders: [{name: 'Access-Control-Allow-Origin', value: '*'},
      {name: 'Content-Type', value: 'application/json'}],
  });
  try {
    await call('Page.enable');
    await call('Network.enable');
    await call('Page.addScriptToEvaluateOnNewDocument', {source: `
      globalThis.errors = [];
      addEventListener('error', event => errors.push(event.message));
      addEventListener('unhandledrejection', event => errors.push(String(event.reason)));
    `});
    await call('Fetch.enable', {patterns: [{urlPattern: replyURL + '*'}]});
    return await run({page, call, requests, held, reply});
  } finally {
    browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener), 1);
    await browser.cdp.send('Target.closeTarget', {targetId});
    server.stop(true);
  }
}

async function delivery({mode, size, seed, counted = true, directory = mode, outlet}) {
  return withDeliveryPage(directory, async ({page, call, requests, held, reply}) => {
    const [width, height] = profile.viewport;
    await call('Emulation.setDeviceMetricsOverride', {width, height, deviceScaleFactor: 1, mobile: true});
    await call('Emulation.setCPUThrottlingRate', {rate: profile.cpu_slowdown});
    await call('Network.emulateNetworkConditions', {
      offline: false, latency: profile.rtt_ms, connectionType: 'cellular3g',
      downloadThroughput: profile.down_kbps * 1000 / 8, uploadThroughput: profile.up_kbps * 1000 / 8,
    });
    let probe;
    if (counted) {
      probe = await installProbes(page, seed);
    } else if (seed) {
      const {turn} = await functionEntries(page, ['turn']);
      await call('Profiler.stopPreciseCoverage');
      await installOmission(page, turn.location, {catalogue: true, input: false}, 'previous');
    } else {
      await page.load();
    }
    if (size) await page.evaluate(`${get('fill-' + size)}.click()`);
    expect(await page.evaluate(`${get('catalogue')}.children.length`)).toBe(size);
    await page.evaluate(`${get('open')}.click()`);
    await fixtureReady(page, 'held reply', `${get('status')}?.textContent==='Waiting'`);
    const id = await held();
    expect(await page.evaluate(`!!${get('catalogue')}.closest('[inert]')`)).toBe(true);
    expect(await page.evaluate(`!!${get('reply')}.closest('[inert]')`)).toBe(false);
    await page.evaluate(frames);
    await page.evaluate(`{
      const pane = ${get('reply')}, changes = [];
      const observer = new MutationObserver(records => changes.push(...records));
      observer.observe(document.querySelector('main'), {characterData:true, childList:true, attributes:true, subtree:true});
      globalThis.deliveryWrites = () => [...changes, ...observer.takeRecords()].map(record =>
        [record.type, pane.contains(record.target)]);
    }`);
    if (counted) {
      await call('Profiler.takePreciseCoverage');
      await page.evaluate('journeyProbe.begin()');
    } else if (!outlet) {
      await call('Profiler.enable');
      await call('Profiler.setSamplingInterval', {interval: 100});
      await call('Profiler.start');
    }
    await reply(id, 'Delivered');
    if (outlet) {
      await fixtureReady(page, 'covered detail after delivery', `!!${get('reply')}?.closest('[inert]')`);
      const actual = await page.evaluate(`[!!${get('catalogue')}.closest('[inert]'), errors]`);
      const assertOutcome = () => expect(actual, 'catalogue is visible after delivery').toEqual([false, []]);
      if (seed) {
        expect(await page.evaluate('omissions'), 'outlet input was omitted').toBeGreaterThan(0);
        expect(assertOutcome).toThrow('catalogue is visible after delivery');
        expect(actual).toEqual([true, []]);
        console.log(`DELIVERY_OUTLET ${mode} seed: catalogue and detail stayed inert`);
      } else {
        assertOutcome();
      }
      return;
    }
    await fixtureReady(page, 'delivered reply', `${get('status')}.textContent==='Ready'`);
    expect(await page.evaluate(`[${get('answer')}.textContent, errors]`)).toEqual(['Delivered', []]);
    const work = counted ? await readCounts(page, probe, false) : scriptTime((await call('Profiler.stop')).profile);
    const writes = await page.evaluate('deliveryWrites()');
    expect(requests).toHaveLength(1);
    return counted ? {...work, observedWrites: writes} : work;
  });
}

function scriptTime({nodes, samples, timeDeltas}) {
  const byId = new Map(nodes.map(node => [node.id, node]));
  const pending = nodes.filter(node => node.callFrame.functionName === 'deliver').map(node => node.id);
  const descendants = new Set();
  while (pending.length) {
    const id = pending.pop();
    descendants.add(id);
    pending.push(...(byId.get(id).children ?? []));
  }
  const ms = samples.reduce((time, id, i) => time + (descendants.has(id) ? timeDeltas[i] : 0), 0) / 1000;
  expect(ms).toBeGreaterThan(0);
  return ms;
}

function reading(mode, size, work) {
  const {bindings, writes, turns, turnMs, rows, iterations, sites, observedWrites, seededScopes} = work;
  return {mode, size, bindings, writes, turns, turnMs, rows, iterations, captures: sites.scopeCapture,
    kept: sites.kept, comparisons: sites['shapeSameInputs.elements'], observedWrites, seededScopes};
}

function check(readings) {
  const retained = readings.filter(row => row.rows);
  if (retained.length) {
    throw Error(retained.map(({mode, size, rows}) => `${mode}/${size}: ${rows} retained rows at delivery`).join('\n'));
  }
  for (const row of readings) {
    const {mode, size, bindings, turns, writes, observedWrites} = row;
    const base = readings.find(row => row.mode === mode && row.size === 0);
    expect({bindings, turns, writes}).toEqual({bindings: 2, turns: 1, writes: 2});
    expect(observedWrites).toEqual([['characterData', true], ['characterData', true]]);
    for (const metric of ['iterations', 'captures', 'kept', 'comparisons']) {
      expect(row[metric], `${mode}/${size}: ${metric}`).toBeLessThanOrEqual(base[metric]);
      if (size === 64) expect(row[metric], `${mode}/${size}: ${metric}`)
        .toBe(readings.find(row => row.mode === mode && row.size === 8)[metric]);
    }
  }
}

function omitInput(seed) {
  const nativeKept = kept;
  kept = (id, key, inputs, ...args) => {
    const old = (typeof $c === 'undefined' ? bindingCache : $c.bindingCache).get(id + '|' + key);
    const target = seed.catalogue
      ? old?.value?.children?.some(row => row.attrs?.['data-testid'] === 'catalogue')
      : String(id).startsWith('binding:') && old?.value === seed.before;
    if (target) {
      const index = inputs.findIndex(input => seed.failure
        ? Array.isArray(input) && input[0] === seed.input
        : Object.is(input, seed.input));
      if (index >= 0) {
        // Drop the dependency at both comparisons while leaving the read intact.
        old.inputs = old.inputs.with(index, undefined);
        inputs = inputs.with(index, undefined);
        omissions++;
      }
    }
    return nativeKept(id, key, inputs, ...args);
  };
}

async function installOmission(page, location, seed, warmup) {
  await page.evaluate('globalThis.omissions = 0');
  const condition = `((${omitInput.toString()})(${JSON.stringify(seed)}), false)`;
  const {breakpointId} = await page.call('Debugger.setBreakpoint', {location, condition});
  try {
    await page.evaluate(`${get(warmup)}.click()`);
  } finally {
    await page.call('Debugger.removeBreakpoint', {breakpointId});
  }
}

const coveredCases = [
  {name: 'shows the home reply after returning to a retained tab', path: 'tab',
    id: 'home-value', before: 'Empty', input: 'Home payload', after: 'Home payload'},
  {name: 'shows the first detail reply after Back from a second visit of the same name', path: 'stack',
    id: 'detail-a', before: 'Awaiting A', input: 'Payload A', after: 'Payload A'},
  {name: 'shows the new visit’s reply after replacing the route', path: 'replace',
    id: 'replacement-value', before: 'Empty', input: 'Replacement payload', after: 'Replacement payload'},
  {name: 'shows pending cleared by a reply while the visit was covered', path: 'tab',
    id: 'home-pending', before: 'Waiting', input: false, after: 'Settled'},
  {name: 'shows the failed flag set while the visit was covered', path: 'failure',
    id: 'home-failed', before: 'OK', input: true, after: 'Failed'},
  {name: 'shows the failure value set while the visit was covered', path: 'failure',
    id: 'home-failure', before: 'none', input: 'error', after: 'error', failure: true},
];

async function observeDelivery(page, includeTurn = false) {
  const entries = await functionEntries(page, includeTurn ? ['turn', 'deliver'] : ['deliver']);
  await page.call('Profiler.stopPreciseCoverage');
  await page.evaluate('globalThis.deliveryReceipts = []');
  await page.call('Debugger.setBreakpoint', {location: entries.deliver.location,
    condition: '(queueMicrotask(() => deliveryReceipts.push(verdict)), false)'});
  return entries;
}

async function coveredDelivery(mode, journey, seeded) {
  return withDeliveryPage(join('covered', mode), async ({page, requests, held, reply}) => {
    const entries = await observeDelivery(page, seeded);
    const click = id => page.evaluate(`${get(id)}.click()`);
    const read = id => page.evaluate(`${get(id)}?.textContent`);
    const inert = id => page.evaluate(`!!${get(id)}.closest('[inert]')`);
    const visible = id => fixtureReady(page, id + ' visible',
      `${get(id)} && !${get(id)}.closest('[inert]') && getComputedStyle(${get(id)}).visibility==='visible'`);
    if (seeded) {
      await installOmission(page, entries.turn.location, journey, 'home');
    }
    const home = await held('/home');
    const deliver = async (id, value, count, status = 200) => {
      await reply(id, value, status);
      await fixtureReady(page, 'accepted reply ' + count, `deliveryReceipts.length === ${count}`);
      expect(await page.evaluate('deliveryReceipts')).toEqual(Array(count).fill('Accepted'));
    };
    const {id, before, after} = journey;
    let expectedRequests;
    if (journey.path === 'stack') {
      await click('open-a');
      await visible(id);
      expect(await read(id)).toBe(before);
      const a = await held('/a');
      await click('open-b');
      await visible('detail-b');
      expect(await inert(id)).toBe(true);
      const b = await held('/b');
      await deliver(b, 'Payload B', 1);
      expect(await read('detail-b')).toBe('Payload B');
      await deliver(a, 'Payload A', 2);
      expect(await inert(id)).toBe(true);
      await click('previous');
      await visible(id);
      expect(await page.evaluate('location.pathname')).toBe('/detail/a');
      expectedRequests = ['/home', '/a', '/b'];
    } else if (journey.path === 'replace') {
      await click('open-a');
      await visible('detail-a');
      await held('/a');
      const nearestPane = id => `${get(id)}.closest('[data-testid^="pane-"]')`;
      await page.evaluate(`globalThis.oldPane = ${nearestPane('detail-a')}; true`);
      await click('replace');
      await visible(id);
      expect(await page.evaluate(`[location.pathname, oldPane.isConnected, oldPane.dataset.testid === ${nearestPane(id)}.dataset.testid]`))
        .toEqual(['/alternate', false, false]);
      expect(await read(id)).toBe(before);
      await deliver(await held('/replacement'), 'Replacement payload', 1);
      expectedRequests = ['/home', '/a', '/replacement'];
    } else {
      await visible(id);
      expect(await read(id)).toBe(before);
      await click('other');
      expect(await inert(id)).toBe(true);
      expect(await page.evaluate('location.pathname')).toBe('/other');
      await deliver(home, 'Home payload', 1, journey.path === 'failure' ? 503 : 200);
      expect(await inert(id)).toBe(true);
      await click('home');
      await visible(id);
      expect(await page.evaluate('location.pathname')).toBe('/');
      expectedRequests = ['/home'];
    }
    expect(requests.map(request => request.request.url)).toEqual(expectedRequests.map(key => replyURL + key));
    expect(await page.evaluate('errors')).toEqual([]);
    const actual = await read(id);
    const assertOutcome = () => {
      if (actual !== after) throw Error(`${id}: expected ${after}, observed ${actual}`);
    };
    if (seeded) {
      expect(await page.evaluate('omissions'), 'resource input was omitted').toBeGreaterThan(0);
      expect(assertOutcome).toThrow(`${id}: expected ${after}, observed ${before}`);
    } else {
      assertOutcome();
    }
    console.log(`DELIVERY_COVERED ${mode} ${seeded ? 'seed' : 'actual'} ${id}: ${actual}`);
  });
}

describe('resource delivery', () => {
  beforeAll(async () => {
    output = process.env.EXACT_DELIVERY_OUTPUT ?? (temp = mkdtempSync(join(tmpdir(), 'exact-delivery-')));
    if (temp) {
      const cargo = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'turn-journey',
        'delivery_'], {
        env: {...process.env, CARGO_INCREMENTAL: '0', EXACT_DELIVERY_OUTPUT: temp,
          EXACT_DELIVERY_OUTLET_OUTPUT: join(temp, 'outlet'),
          EXACT_DELIVERY_MOUNT_OUTPUT: join(temp, 'mount'),
          EXACT_DELIVERY_MOUNT_SPLIT_OUTPUT: join(temp, 'mount-split'),
          EXACT_DELIVERY_MOUNT_PLAIN_OUTPUT: join(temp, 'mount-plain'),
          EXACT_DELIVERY_MOUNT_SMALL_OUTPUT: join(temp, 'mount-small'),
          EXACT_DELIVERY_MOUNT_SIBLING_OUTPUT: join(temp, 'mount-sibling'),
          EXACT_DELIVERY_SCROLL_MEMBERSHIP_OUTPUT: join(temp, 'membership'),
          EXACT_DELIVERY_VIRTUAL_SCROLL_OUTPUT: join(temp, 'virtual'),
          EXACT_DELIVERY_COVERED_OUTPUT: join(temp, 'covered'),
          EXACT_DELIVERY_REFRESH_OUTPUT: join(temp, 'refresh'),
          EXACT_DELIVERY_TIMED_OUTPUT: join(temp, 'timed'),
          EXACT_DELIVERY_VIEWPORT_OUTPUT: join(temp, 'viewport'),
          EXACT_DELIVERY_WRITES_OUTPUT: join(temp, 'writes'),
          EXACT_DELIVERY_REFUSAL_OUTPUT: join(temp, 'refusal')},
        stdout: 'inherit', stderr: 'inherit',
      });
      expect(await cargo.exited).toBe(0);
    }
    browser = await cdpBrowser({needs: ['perf']});
  }, 240000);

  afterAll(async () => {
    await browser?.close();
    if (temp) rmSync(temp, {recursive: true, force: true});
  });

  test('a delivered reply visits zero retained rows and stays within the empty-list counts', async () => {
    const readings = [];
    for (const mode of modes) for (const size of sizes) {
      readings.push(reading(mode, size, await delivery({mode, size})));
    }
    console.log(JSON.stringify(readings));
    check(readings);
  }, 120000);

  registerMountTests({test, modes, sizes, withDeliveryPage, get, frames});

  for (const mode of modes) {
    test(mode + ' shows the catalogue when the outlet selects it on delivery', async () => {
      await delivery({mode, size: 0, counted: false, directory: join('outlet', mode), outlet: true});
    }, 30000);

    test(mode + ' refuses an omitted input for the pane outlet', async () => {
      await delivery({mode, size: 0, counted: false, directory: join('outlet', mode), outlet: true, seed: 'outlet'});
    }, 30000);

    test(mode + ' refreshes only the named read and retains its value until delivery', async () => {
      for (const seed of [false, true]) {
        await withDeliveryPage(join('refresh', mode), async ({page, held, reply}) => {
          await page.load();
          await page.evaluate(`${get('open-a')}.click()`);
          await reply(await held('/a'), 'First');
          const detail = `${get('detail-a')}?.textContent`;
          await fixtureReady(page, 'first detail reply', `${detail}==='First'`);
          const requests = await page.evaluate(`{
            const send = fetch, calls = [];
            window.fetch = (url, options) => {
              calls.push([url, options.cache]);
              return send(url, options);
            };
            ${get('reload')}.click();
            calls;
          }`);
          expect(requests).toEqual([[replyURL + (seed ? '/home' : '/a'), 'reload']]);
          expect(await page.evaluate(detail)).toBe('First');
          if (seed) return;
          await reply(await held('/a', 1), 'Fresh');
          await fixtureReady(page, 'refreshed detail', `${detail}==='Fresh'`);
          expect(await page.evaluate('errors')).toEqual([]);
        }, seed ? html => {
          expect(html.split('forced.add(1);')).toHaveLength(2);
          return html.replace('forced.add(1);', 'forced.add(0);');
        } : undefined);
      }
    }, 30000);

    for (const variant of ['timed', 'viewport', 'writes']) {
      test(mode + ' ' + variant + ' a timer refresh opens an earlier read gated by the pending reply', async () => {
        const run = seed => withDeliveryPage(join(variant, mode), async ({page, call, held, reply}) => {
          await call('Page.addScriptToEvaluateOnNewDocument', {source: `
            let now = 0, wake;
            window.exactClock = {
              now: () => now,
              clear: () => wake = undefined,
              set: (fire, delay) => wake = {fire, delay},
            };
            const send = fetch;
            window.calls = [];
            window.fetch = (url, options) => {
              calls.push([url, options.cache]);
              return send(url, options);
            };
          `});
          await page.load();
          await page.evaluate(`${get('open-a')}.click()`);
          const batch = [[replyURL + '/home', 'reload'], [replyURL + '/item-a', 'reload']];
          if (variant === 'viewport') expect(await page.evaluate(`Number(${get('width')}.textContent)`)).toBeGreaterThan(0);
          const first = await page.evaluate('calls.splice(0)');
          if (seed) {
            expect(first).toEqual(batch.slice(1));
            return;
          }
          expect(first).toEqual(batch);
          await reply(await held('/item-a'), 'First');
          const detail = `${get('detail-a')}?.textContent`;
          await fixtureReady(page, 'timer before refresh', `${detail}==='First'`);
          expect(await page.evaluate('wake.delay')).toBe(300);
          expect(await page.evaluate('now = 300; wake.fire(); calls.splice(0)')).toEqual(batch);
          expect(await page.evaluate(detail)).toBe('First');
          await reply(await held('/item-a', 1), 'Fresh');
          await fixtureReady(page, 'timer after refresh', `${detail}==='Fresh'`);
          expect(await page.evaluate('[calls, errors, !!wake]')).toEqual([[], [], false]);
        }, seed ? html => {
          const ordered = /for\(const index of (\[[\d, ]+\])\)\{const row=(?:\$c\.)?resources\[index\];/g;
          expect(html.match(ordered)).toHaveLength(1);
          return html.replace(ordered, (loop, order) =>
            loop.replace(order, JSON.stringify(JSON.parse(order).map((_, index) => index))));
        } : undefined);
        await run(false);
        await run(true);
      }, 30000);
    }

    test(mode + ' a refused detail cancels the home request before its late reply', async () => {
      for (const seed of [false, true]) {
        await withDeliveryPage(join('refusal', mode), async ({page, call}) => {
          await call('Page.addScriptToEvaluateOnNewDocument', {source: `
            window.exactClock = {now: () => 0, set() {}, clear() {}};
            window.requests = [];
            window.fetch = (url, {signal}) => new Promise(resolve => requests.push({
              url, signal, reply: (value, bad) => resolve(Response.json({value, bad})),
            }));
          `});
          await observeDelivery(page);
          await page.evaluate(`${get('open-a')}.click()`);
          expect(await page.evaluate('requests.map(r => r.url)')).toEqual([
            replyURL + '/home', replyURL + '/item-a',
          ]);
          await page.evaluate("requests[1].reply('Invalid', true)");
          await fixtureReady(page, 'refused detail', `${get('detail-state')}?.textContent==='Failed'`);
          const cancelled = await page.evaluate('requests[0].signal.aborted');
          // Complete even after abort. The covered pane repaints when Back reveals it.
          await page.evaluate("requests[0].reply('Stale', false)");
          await fixtureReady(page, 'late home delivery', 'deliveryReceipts.length === 2');
          expect(await page.evaluate('deliveryReceipts[0]')).toBe('CommitRefused');
          if (mode === 'development') {
            // Only the delivery log records a cancelled ticket's own verdict.
            expect(await page.evaluate('document.body.exact.deliveries.map(d => [d.ticket, d.verdict])'))
              .toEqual([[2, 'CommitRefused'], [1, seed ? 'Accepted' : 'Cancelled']]);
          }
          await page.evaluate(`${get('previous')}.click()`);
          await fixtureReady(page, 'revealed home', "location.pathname==='/' && !navigation.transition");
          const home = await page.evaluate(`[${get('home-value')}.textContent, ${get('home-pending')}.textContent, requests.length, errors]`);
          expect([cancelled, ...home]).toEqual([!seed, seed ? 'Stale' : 'Empty', 'Settled', 2, []]);
        }, seed ? html => {
          const release = 'function release(){';
          expect(html.split(release)).toHaveLength(2);
          return html.replace(release, release + 'if(resources[1].failed)return;');
        } : undefined);
      }
    }, 30000);

    for (const journey of coveredCases) {
      test(mode + ' ' + journey.name, () => coveredDelivery(mode, journey, false), 30000);
      test(mode + ' refuses an omitted input for ' + journey.id,
        () => coveredDelivery(mode, journey, true), 30000);
    }

    test(mode + ' refuses a reply that invalidates the unrelated covered pane', async () => {
      const seed = reading(mode, 64, await delivery({mode, size: 64, seed: 'delivery-scope'}));
      expect(seed.seededScopes).toBe(1);
      expect(() => check([seed])).toThrow(`${mode}/64: 64 retained rows at delivery`);
      console.log('DELIVERY_SEED=' + JSON.stringify(seed));
    }, 30000);
  }

  if (process.env.EXACT_DELIVERY_PAIRS) {
    test('eleven interleaved mobile lab pairs cover the full delivery window', async () => {
      const pairs = [];
      for (let i = 0; i < 11; i++) {
        const pair = {};
        for (const side of i % 2 ? ['candidate', 'control'] : ['control', 'candidate']) {
          pair[side] = await delivery({directory: side + '/release', size: 64, counted: false});
        }
        pairs.push(pair);
      }
      console.log('DELIVERY_MS=' + JSON.stringify(pairs));
    }, 180000);
  }
});
