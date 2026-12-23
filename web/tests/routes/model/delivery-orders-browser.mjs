// Reuses the named walks with a real Navigation API and the emitted DOM.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {chromium, firefox, webkit} from 'playwright-core';
import {abc, action, arrive, back, fragment, history, redirectOrders} from './delivery-orders-schedules.mjs';
import {namedOrders} from './delivery-orders-named.mjs';
import {once} from '../../support/differential.mjs';
import {routeScripts} from '../../support/route-scripts.mjs';

const burst = {name:'native Back, two pushes and toolbar Back', fixture:'order-tabs',
  events:[...['push-a','push-b','push-c','back','push-x','push-y'].map(id => ['action',id]), ['toolbar',-1]]};

const seeds = {
  'unexpected-page-error': ['</body>',
    "<script>setTimeout(()=>{throw Error('scheduled unexpected page error');},0)</script></body>"],
  'capture-without-address': ['pending||routeAddress()!==routeTop()[2]', 'pending'],
  'release-newer-request': ['if(!publishing&&navigationType)pending=null;', 'if(navigationType)pending=null;'],
  'write-without-publication-guard': [
    /(if\(url&&!active\)\{\s*)publishing\+\+;(\s*try\{stamp\(url,[^;]+;\}\s*finally\{)publishing--;/,
    '$1$2',
  ],
  'unowned-fragment-landing': ['||historyEntry()!==entry', ''],
  'unowned-fragment-scroll': ['||entry.key!==historyEntry().key', ''],
  'forgotten-landing-visit': ['routeTop()!==visit||', ''],
  'forget-heading-landing': ['if(from===entry)entry=historyEntry();', ''],
};

const landing = 'receipt before the next frame carries the heading landing';
const newerGo = 'older receipt cannot land the newer Go';
const scrollCases = {
  'receipt before the next frame carries the shared scroll reset': {before:[arrive()], scroll:0},
  'wheel after the receipt cancels the shared scroll reset': {before:[arrive(), ['wheel']]},
  'fragment changes the entry before the frame': {before:[fragment]},
  'tab changes the entry before the frame': {before:[['checkpoint-frames'], action('other')], scroll:0},
};
const arrivalOrders = [
  {name:newerGo, fixture:'order-presentation',
    events:[...abc, ['frames'], back, ...history('x'), action('go-a'), arrive(), ['frames']]},
  ...Object.entries(scrollCases).map(([name, {before}]) => ({name, fixture:'order-shared-scroll',
    events:[...history('a', 'b'), ['frames'], ['scroll', 180], back, ...history('x'), ...before, ['frames', name.startsWith('tab') ? 'prior' : undefined]]})),
];
const realTimers = ['push', 'replace'].map(verb => {
  const name = verb + '/1/0/arrival';
  return [...redirectOrders()].find(walk => walk.name === name);
});

function outcome(base, view = base, candidate = base, errors = []) {
  return {main:[base, view, []], rule:[candidate, view, errors]};
}
const expectedOrders = {
  'committed rejects before late arrival': outcome('/b'),
  'finished rejects before late arrival': outcome('/b'),
  'Firefox rejection then two arrivals': outcome('/a'),
  'late folded Back': outcome('/a'),
  'late arrival after accepted push': outcome('/b', '/x', '/x'),
  'silent push edit then reload': outcome('/x'),
  'held tab then two pushes, refused': outcome('/y'),
  'held replace of arrival then push': outcome('/b', '/y', '/y'),
  'held fragment then push with draft': outcome('/'),
  'correction throw': outcome('/b', '/a'),
  'correction missing': outcome('/b', '/a'),
  'correction committed': outcome('/b', '/a'),
  'cache first then entry change': outcome('/b'),
  'entry change then cache with newer request': outcome('/a'),
  'promise before entry change': outcome('/b', '/x', '/x'),
  'initial traversal throws': outcome('/c', '/b'),
  'intermediate settlement push throws': outcome('/b', '/y', '/b', ['scheduled history push 1']),
  'nested publication from push listener': outcome('/x', '/y'),
  'focus changed before held replacement arrives': outcome('/b', '/r', '/r'),
  'corrective push bypasses authored navigate': outcome('/b', '/x', '/x'),
  'focus capture after a refused Back avoids its source entry': outcome('/x'),
  [landing]: outcome('/a', '/x', '/x'),
  'old receipt keeps the newer folded Back': outcome('/'),
  'Back returns to a kept edit on a discarded entry': outcome('/x'),
  [newerGo]: outcome('/b', '/a', '/a'),
  'receipt before the next frame carries the shared scroll reset': outcome('/a', '/x', '/x'),
  'wheel after the receipt cancels the shared scroll reset': outcome('/a', '/x', '/x'),
  'fragment changes the entry before the frame': outcome('/x#details', '/x'),
  'tab changes the entry before the frame': outcome('/other'),
  'push/1/0/arrival': outcome('/b', '/y', '/y'),
  'replace/1/0/arrival': outcome('/b', '/y', '/y'),
};

function setup({controlled, holdFrames, redirect}) {
  const {navigation} = window;
  if (!navigation) throw Error('Navigation API is unavailable');
  const native = navigation.traverseTo.bind(navigation);
  const requests = [], events = [];
  const frames = [];
  let focusCalls = 0;
  history.scrollRestoration = 'manual';
  if (holdFrames) {
    window.requestAnimationFrame = callback => frames.push(callback);
    const focus = HTMLElement.prototype.focus;
    HTMLElement.prototype.focus = function (...args) {
      if (['heading','shared-scroll'].includes(this.dataset.testid)) focusCalls++;
      return focus.apply(this, args);
    };
  }
  const scroller = () => document.querySelector('[data-testid=shared-scroll]');
  let checkpoint = 0, refuse, fault, writes = 0, nested, notice, lastEntry, time = 0;
  const address = raw => { const url = new URL(raw); return url.pathname + url.search + url.hash; };
  const current = () => address(location.href);
  const click = name => {
    const button = document.querySelector('[data-testid="'+name+'"]');
    if (!button) throw Error('missing authored control ' + name);
    button.click();
  };
  const log = (...args) => events.push(args);
  addEventListener('pageshow', event => log('pageshow', event.persisted, current(), event.isTrusted));
  navigation.addEventListener('navigate', event => log('navigate', event.navigationType,
    address(event.destination.url), event.userInitiated, event.isTrusted, event.canIntercept));
  navigation.addEventListener('currententrychange', event => {
    log('entry-change', event.navigationType, current(), event.isTrusted);
    if (event.navigationType !== 'traverse') return;
    lastEntry = event;
    if (notice) {
      event.stopImmediatePropagation();
      if (notice === 'cache-first') dispatchEvent(new PageTransitionEvent('pageshow', {persisted:true}));
    }
  });
  const navigatorPush = history.pushState.bind(history);
  if (controlled) history.pushState = (...args) => {
    if (++writes === fault) {
      log('push threw', writes, args[2]);
      throw new DOMException('scheduled history push '+writes, 'SecurityError');
    }
    navigatorPush(...args);
    const action = nested;
    nested = null;
    if (action) click(action);
  };
  if (controlled) {
    const realTime = performance.now.bind(performance);
    performance.now = () => realTime() + time;
    navigation.traverseTo = key => {
      const entry = navigation.entries().find(item => item.key === key);
      const target = entry && address(entry.url);
      const exception = refuse;
      refuse = null;
      log('submitted', target, exception ?? null);
      if (exception === 'throw') throw new DOMException('scheduled submit', 'InvalidStateError');
      if (exception === 'missing') return {};
      const committed = Promise.withResolvers(), finished = Promise.withResolvers();
      committed.promise.catch(() => {});
      finished.promise.catch(() => {});
      requests.push({key, committed, finished, delivered:false});
      return {committed:committed.promise, finished:finished.promise};
    };
  } else {
    navigation.traverseTo = (key, options) => {
      const entry = navigation.entries().find(item => item.key === key);
      log('submitted native', entry && address(entry.url));
      return native(key, options);
    };
  }
  const turn = () => new Promise(resolve => setTimeout(resolve, 0));
  function settled(promises) {
    let deadline;
    return Promise.race([
      Promise.allSettled(promises),
      new Promise(resolve => { deadline = setTimeout(() => resolve([]), 1600); }),
    ]).finally(() => clearTimeout(deadline));
  }
  async function browserArrival(index, mode) {
    const request = requests[index];
    if (!request) return 'no submission';
    if (!navigation.entries().some(entry => entry.key === request.key)) return 'disposed destination';
    request.delivered = true;
    notice = mode === 'entry' ? null : mode;
    try {
      const {committed, finished} = native(request.key);
      const [result] = await settled([committed, finished]);
      if (!result) { log('native delivery stayed pending', current()); return 'no native receipt'; }
      log('native committed', result.status, current());
      if (mode === 'promise-first' && result.status === 'fulfilled') request.committed.resolve(result.value);
      return result.status;
    } finally { notice = null; }
  }
  async function toolbar(delta) {
    const target = navigation.entries()[navigation.currentEntry.index + delta];
    if (!target) return 'no toolbar destination';
    // The History API requests the browser's actual Back or Forward without a toolbar window.
    return new Promise(resolve => {
      const done = status => {
        clearTimeout(timeout);
        navigation.removeEventListener('currententrychange', onChange);
        resolve(status);
      };
      const onChange = () => { if (navigation.currentEntry.key === target.key) done('delivered'); };
      const timeout = setTimeout(() => done('native history.go did not reach its offered entry'), 1600);
      navigation.addEventListener('currententrychange', onChange);
      history.go(delta);
    });
  }
  window.deliveryProbe = {
    read: () => ({
      address:current(), view: document.querySelector('[data-testid=top]')?.textContent,
      value:document.querySelector('[data-testid=count]')?.textContent,
      navigations:document.querySelector('[data-testid=navigations]')?.textContent,
      focus:document.activeElement?.dataset.testid ?? document.activeElement?.localName,
      entries:navigation.entries().map(entry => [address(entry.url), entry.getState()?.router?.stack.at(-1)?.[2]]),
      focusCalls, scroll:scroller()?.scrollTop,
      focuses:navigation.entries().map(entry => [address(entry.url), entry.getState()?.focusVisit]),
      events:events.slice(),
    }),
    async group(steps) {
      const results = [];
      let framesBeforeReceipt;
      for (const [kind, arg, mode] of steps) {
        let result = 'delivered';
        if (kind === 'action') click(arg);
        else if (kind === 'link') click('fragment-link');
        else if (kind === 'advance') {
          if (redirect) {
            const deadline = performance.now() + 1500;
            while (deliveryProbe.read().view !== '/x' && performance.now() < deadline) await turn();
          } else time += arg;
        }
        else if (kind === 'refuse-traversal') refuse = arg;
        else if (kind === 'focus-control') document.querySelector('[data-testid='+arg+']').focus();
        else if (kind === 'scroll') {
          document.activeElement?.blur();
          scroller().scrollTop = arg;
        }
        else if (kind === 'checkpoint-frames') checkpoint = frames.length;
        else if (kind === 'frames') {
          for (const frame of frames.splice(0, arg === 'prior' ? checkpoint : frames.length)) frame(performance.now());
        }
        else if (kind === 'push-fault') { fault = arg; writes = 0; }
        else if (kind === 'nested-push') nested = arg;
        else if (kind === 'toolbar') result = await toolbar(arg);
        else if (kind === 'arrival') {
          framesBeforeReceipt = frames.length;
          result = controlled ? await browserArrival(arg, mode) : 'native schedules its own arrival';
        }
        else if (kind === 'reject-phase' || kind === 'promise') {
          const request = requests[arg];
          if (!request) result = 'no submission';
          else if (kind === 'reject-phase') request[mode[0]].reject(new DOMException('scheduled reject', mode[1]));
          else request[mode].resolve(navigation.currentEntry);
        } else if (kind === 'cache-notice') dispatchEvent(new PageTransitionEvent('pageshow', {persisted:true}));
        else if (kind === 'repeat' && lastEntry) navigation.dispatchEvent(new NavigationCurrentEntryChangeEvent(
          'currententrychange', {navigationType:'traverse', from:lastEntry.from}));
        else if (kind === 'drain') {
          for (let i = 0; i < requests.length && i < 8; i++)
            if (!requests[i].delivered) await browserArrival(i, 'entry');
        }
        results.push(result);
      }
      await turn();
      if (holdFrames && framesBeforeReceipt !== undefined)
        log('landing callbacks scheduled by receipt', frames.length - framesBeforeReceipt);
      return {results, ...deliveryProbe.read()};
    },
  };
}

function serve(publication, seed) {
  const scripts = routeScripts();
  const rows = JSON.parse(readFileSync(join(publication, 'routes.json'), 'utf8'));
  return Bun.serve({hostname:'127.0.0.1', port:0, async fetch(request) {
    const {pathname} = new URL(request.url);
    if (pathname.startsWith('/regions/')) return scripts.region(publication, pathname);
    const row = rows.find(row => row.pattern === pathname);
    if (!row) return new Response(null, {status:404});
    const document = await Bun.file(join(publication, row.document)).text();
    const body = !seed ? document : seed[0] === '</body>' ? once(document, ...seed)
      : scripts.edit(publication, document, source => once(source, ...seed));
    return new Response(body,
      {headers:{'content-type':'text/html'}});
  }});
}

function within(work, name) {
  let deadline;
  return Promise.race([
    work,
    new Promise((_, reject) => { deadline = setTimeout(() => reject(Error(name + ' deadline')), 6500); }),
  ]).finally(() => clearTimeout(deadline));
}

async function run(browser, engine, tree, root, profile, walk, controlled) {
  const holdFrames = walk.name === landing || arrivalOrders.includes(walk);
  const server = serve(join(root, 'delivery-' + walk.fixture, profile), seeds[tree]);
  const context = await within(browser.newContext(), 'new context');
  const page = await within(context.newPage(), 'new page'), errors = [], trace = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.addInitScript(setup, {controlled, holdFrames, redirect:walk.redirect});
    await page.goto(server.url.href, {waitUntil:'domcontentloaded', timeout:5000});
    const ready = () => page.waitForFunction(() => !!navigation.currentEntry.getState()?.router, null, {polling:10, timeout:5000});
    await ready();
    assert.equal(await page.locator('[data-testid=top]').textContent({timeout:2000}), '/');
    const steps = [];
    const play = async () => trace.push(await within(
      page.evaluate(events => deliveryProbe.group(events), steps.splice(0)), 'delivery'));
    for (const step of walk.events) {
      if (step[0] === 'reload') {
        await play();
        await page.reload({waitUntil:'domcontentloaded', timeout:5000});
        await ready();
      } else if (step[0] === 'wheel') {
        const bounds = await page.locator('[data-testid=shared-scroll]').boundingBox();
        await page.mouse.move(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
        assert.equal(trace.at(-1).scroll, 0, 'the new visit resets the shared pane in the task');
        await page.mouse.wheel(0, 60);
        await page.waitForFunction(() => deliveryProbe.read().scroll > 0, null, {polling:10, timeout:2000});
        await play();
      } else if (step[0] !== 'carrier') {
        steps.push(step);
        if (controlled && (!['action','refuse-traversal','advance','push-fault'].includes(step[0]) ||
            step[0] === 'advance' && walk.redirect)) await play();
      }
    }
    if (steps.length) await play();
    if (controlled) {
      const expected = expectedOrders[walk.name][tree === 'main' ? 'main' : 'rule'];
      const {address, view, focus, value, events} = trace.at(-1);
      assert.deepEqual([address, view], expected.slice(0, 2), walk.name + ' settles at its expected address and view');
      assert.deepEqual(errors, expected[2], walk.name + ' reports its expected page errors');
      if (walk.name === 'focus changed before held replacement arrives')
        assert.equal(focus, tree === 'main' ? 'edit1' : 'edit2', 'the replacement leaves the chosen control focused');
      if (walk.name === 'silent push edit then reload')
        assert.equal(value, tree === 'main' ? '7' : '0', 'reload presents the expected root value');
      if (walk.redirect) {
        assert.ok(trace.some(step => step.view === '/x'), 'the real timer shows the redirected visit');
        assert.equal(events.filter(([kind, type, url]) =>
          kind === 'entry-change' && type === walk.redirect && url === '/x').length, 1,
          'one real timer writes the redirected visit');
      }
    }
    if (walk.name === 'old receipt keeps the newer folded Back') {
      const settled = trace.at(-1), entries = trace.filter(step => step.results.includes('fulfilled'));
      const main = tree === 'main';
      assert.deepEqual(entries.map(step => [step.address, step.view]), [[main ? '/b' : '/', '/'], ['/a','/']],
        'the newer receipt reaches /a before issuing the folded follow-up');
      assert.deepEqual([settled.address, settled.view, errors], ['/','/',[]]);
      assert.deepEqual(settled.entries, [['/','/'], ['/a','/a'], [main ? '/b' : '/','/'], ['/c','/c'], ['/x','/x']],
        'the newer destination remains a Forward entry');
    }
    if (walk.name === 'Back returns to a kept edit on a discarded entry') {
      const settled = trace.at(-1);
      assert.deepEqual([settled.address, settled.view, settled.value, errors],
        ['/x','/x','7',[]], 'Back reaches /x and exposes its retained value');
      assert.deepEqual(settled.entries, (tree === 'main' ? ['/','/x','/b','/x','/y'] : ['/','/a','/x'])
        .map(url => [url,url]), 'the Forward entries show whether the edit’s record survived');
    }
    if (walk.name === landing) {
      const arrival = trace.find(step => step.results.includes('fulfilled'));
      assert.equal(arrival?.focus, tree === 'main' ? 'heading' : 'body',
        'the native receipt arrives before the scheduled frame');
      assert.deepEqual([trace.at(-1).focus, trace.at(-1).focusCalls], ['heading', 1],
        'the accepted heading receives one focus call');
      assert.deepEqual(trace.at(-1).events.filter(([kind]) => kind === 'landing callbacks scheduled by receipt'),
        [['landing callbacks scheduled by receipt', 0]], 'the receipt schedules no additional frame');
    }
    if (walk.name === newerGo) {
      const settled = trace.at(-1);
      const arrival = trace.find(step => step.results.includes('fulfilled'));
      assert.equal(settled.view, '/a');
      assert.equal(settled.focusCalls, arrival?.focusCalls, 'the older receipt cannot land focus during the frame');
      assert.equal(settled.focus, tree === 'main' ? 'heading' : 'body',
        'only the stamp-only receipt restores focus synchronously');
    }
    if (Object.hasOwn(scrollCases, walk.name)) {
      const settled = trace.at(-1);
      assert.equal(trace.find(step => step.scroll === 180)?.scroll, 180, 'the shared scroller reached the prior position');
      assert.equal(settled.scroll, scrollCases[walk.name].scroll ?? trace.at(-2).scroll, 'the settled shared scroller has the expected position');
      if (walk.name.startsWith('fragment') || walk.name.startsWith('tab')) {
        const beforeFrame = trace.at(-2);
        assert.equal(settled.scroll, beforeFrame.scroll, 'the canceled frame leaves the pane alone');
        assert.deepEqual([settled.focus, settled.focusCalls], [beforeFrame.focus, beforeFrame.focusCalls],
          'the canceled frame does not land focus');
      }
    }
    if (holdFrames) assert.deepEqual(errors, []);
    if (walk.name === 'focus capture after a refused Back avoids its source entry') {
      const focus = trace.at(-1).focuses.find(([url]) => url === '/c');
      assert.deepEqual(focus, ['/c', tree === 'main' ? 3 : 4], 'the refused Back exposes the source entry’s focus owner');
    }
    if (walk.name === 'corrective push bypasses authored navigate') {
      const settled = trace.at(-1), receipt = settled.events.findIndex(([kind, type]) =>
        kind === 'entry-change' && type === 'traverse');
      assert.ok(receipt >= 0, 'the engine delivered the receipt');
      if (tree !== 'main') {
        const write = settled.events.slice(receipt + 1).find(([kind, type]) => kind === 'navigate' && type === 'push');
        assert.equal(write?.[2], '/x', 'the receipt made the corrective push');
        if (engine === 'chromium') assert.equal(write[5], true, 'Chromium made the corrective push interceptable');
      }
      assert.deepEqual([settled.navigations, errors], ['0', []], 'a corrective push runs no authored navigate');
      const realLink = await page.evaluate(async () => {
        await navigation.navigate('/y').finished;
        return deliveryProbe.read();
      });
      assert.deepEqual([realLink.view, realLink.navigations], ['/y', '1'], 'an independent navigation runs the handler once');
    }
    if (walk === burst) {
      const settled = trace.at(-1);
      const receipts = settled.events.filter(([event, kind]) => event === 'entry-change' && kind === 'traverse')
        .map(([, , url]) => url);
      const main = tree === 'main';
      const firstArrives = engine === 'chromium';
      assert.deepEqual(receipts, firstArrives ? main ? ['/b','/x'] : ['/b'] : ['/x'],
        'the engine delivers its recorded burst order');
      assert.deepEqual(settled.events.filter(([event]) => event === 'submitted native'),
        [['submitted native','/b']], 'the burst submits one native Back to /b');
      for (const url of ['/x','/y']) assert.ok(settled.events.some(([event, kind, entry]) =>
        event === 'entry-change' && kind === 'push' && entry === url), 'the engine accepted the push to ' + url);
      const entries = firstArrives && !main ? ['/','/a','/b','/y'] : ['/','/a','/b','/c','/x','/y'];
      const top = firstArrives && !main ? '/y' : '/x';
      assert.deepEqual([settled.address, settled.view, settled.entries, errors],
        [top, top, entries.map(url => [url, firstArrives && main && url === '/b' ? '/y' : url]), []],
        'the burst settles its address, view and browser entry records');
    } else if (!controlled) {
      await page.waitForFunction(() => location.pathname === '/a');
      const native = await page.evaluate(() => deliveryProbe.read());
      assert.deepEqual(errors, [], 'native navigation did not throw');
      assert.equal(native.view, '/a', 'native Back shows its destination');
      assert.deepEqual(native.entries, [['/','/'], ['/a','/a'], ['/b','/b']], 'native Back preserves Forward');
      assert.equal(native.events.filter(([type, kind]) => type === 'entry-change' && kind === 'traverse').length,
        1, 'one native traversal reaches the session');
      trace.push(native);
    }
    console.info(JSON.stringify({engine, tree, profile, walk:walk.name, controlled, errors, trace}));
  } catch (error) {
    console.error(JSON.stringify({engine, tree, profile, walk:walk.name, trace}));
    throw error;
  } finally {
    await server.stop(true);
    await within(context.close(), 'close context');
  }
}

const nativeOnly = process.argv.includes('--native-only');
const burstOnly = process.argv.includes('--burst');
const matches = process.env.EXACT_ROUTE_ORDER_WALK?.split('|');
assert.ok(process.argv.slice(2).every(arg => !arg.startsWith('--') || arg === '--native-only' || arg === '--burst'),
  'use --native-only or --burst with publication roots');
assert.ok(matches?.every(name => Object.hasOwn(expectedOrders, name) || name === burst.name || name === 'native Back') ?? true,
  'requested browser walks exist');
const trees = process.argv.slice(2).filter(arg => !arg.startsWith('--')).map(input => {
  const [tree, root] = input.split('=', 2);
  return [tree, resolve(root)];
});
assert.ok(trees.length, 'supply publication roots as tree=directory');
const engines = {chromium, firefox, webkit};
const selected = (process.env.EXACT_ROUTE_ORDER_ENGINES ?? Object.keys(engines).join(',')).split(',');
assert.ok(selected.every(engine => Object.hasOwn(engines, engine)), 'choose chromium, firefox or webkit');
let failures = 0;
for (const engine of selected) {
  let browser;
  try {
    browser = await engines[engine].launch({
      headless:engine !== 'webkit' || !process.env.DISPLAY,
      args:engine === 'chromium' ? ['--no-sandbox'] : [],
    });
    for (const [tree, root] of trees) for (const profile of ['development','release']) {
      const control = {name:'native Back', fixture:'order-tabs',
        events:[['action','push-a'], ['action','push-b'], ['action','back']]};
      const walks = nativeOnly ? [control] : burstOnly ? [control, burst] :
        [control, burst, ...[...namedOrders.filter(item => Object.hasOwn(expectedOrders, item.name)), ...arrivalOrders, ...realTimers]];
      const chosen = walks.filter(walk => !matches || matches.includes(walk.name));
      assert.ok(chosen.length, 'the browser walk selection is not empty');
      for (const walk of chosen) {
        const controlled = walk !== control && walk !== burst;
        try { await run(browser, engine, tree, root, profile, walk, controlled); }
        catch (error) {
          failures++;
          console.error(JSON.stringify({engine, tree, profile, walk:walk.name, error:error.message}));
        }
      }
    }
  } catch (error) {
    failures++;
    console.error(JSON.stringify({engine, error:error.message}));
  } finally { await browser?.close(); }
}
process.exitCode = failures ? 1 : 0;
