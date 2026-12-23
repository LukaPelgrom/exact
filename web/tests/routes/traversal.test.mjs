import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import vm from 'node:vm';
import { afterAll, beforeAll, test } from 'bun:test';
import { RouteNode, routeCSS, routeMedia } from '../routes-hostless.mjs';
import { documentFor } from '../routes-publication.mjs';
import { runner } from '../routed-turn-differential/run.mjs';
import { once } from '../support/differential.mjs';
import { routeSource } from '../support/route-scripts.mjs';
import { mounted, pushOnly, scalar, tabs } from './forward-fallback.mjs';

const twoTabs = once(once(tabs, '  action item:\n', `  action more:
    nav = push(nav, path("item", top(nav).id))
  action changeParent:
    nav = replace(nav, "/b")
  action item:
`), '      for tab in nav.tabs key=tab.name', `      button press=more testId="more":
        text "Push"
      button press=changeParent testId="change-parent":
        text "Replace"
      for tab in nav.tabs key=tab.name`);
const tabScroll = once(twoTabs, '      for tab in nav.tabs key=tab.name', `      column height=40 overflow-y="auto":
        text "Scroll" height=80
      for tab in nav.tabs key=tab.name`);

let root;
beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), 'exact-traversal-'));
  await runner(root, Object.entries({scalar,pushOnly,mounted,twoTabs,tabScroll}).map(([id,source]) => ({id,source,entries:['/']})));
}, 180_000);
afterAll(async () => {
  if (root) await rm(root, {recursive:true, force:true});
});

async function carrier(mode, fixture = 'scalar', mutate) {
  const site = join(root, 'sites', fixture, mode);
  const table = JSON.parse(await readFile(join(site, 'routes.json'), 'utf8'));
  const location = new URL('https://routes.invalid/');
  const entries = [{url:'/'}];
  const listeners = new Map();
  let index = 0, serial = 0, body, inspectSaved, inspectLive, script;
  const entry = i => ({
    index:i, key:String(i), id:String(entries[i].id ?? 0), url:new URL(entries[i].url, location).href,
    getState() {
      const state = structuredClone(entries[i].state);
      return inspectSaved?.(i, state) ?? state;
    },
  });
  const emit = (name, event) => {
    for (const listener of listeners.get(name) ?? []) listener(event);
  };
  const current = i => {
    index = i;
    location.href = new URL(entries[i].url, location).href;
  };
  const jump = async i => {
    const from = entry(index);
    current(i);
    await Promise.resolve();
    emit('currententrychange', {navigationType:'traverse', from});
    await Promise.resolve();
  };
  const navigation = {
    get currentEntry() { return entry(index); },
    entries: () => entries.map((_, i) => entry(i)),
    updateCurrentEntry: ({state}) => { entries[index].state = structuredClone(state); },
    addEventListener(name, listener) {
      if (!listeners.has(name)) listeners.set(name, []);
      listeners.get(name).push(listener);
    },
    traverseTo(key) {
      const committed = jump(Number(key));
      return {committed, finished:committed};
    },
  };
  const history = {
    pushState(_, __, url) {
      entries.length = index + 1;
      entries.push({url,id:++serial});
      current(index + 1);
    },
    replaceState(_, __, url) {
      entries[index].url = url;
      entries[index].id = ++serial;
      current(index);
    },
  };
  async function boot(i) {
    current(i);
    listeners.clear();
    const html = await readFile(join(site, documentFor(table, location.pathname).document), 'utf8');
    const scripts = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map(match => match[1]);
    script = routeSource(site, html)?.source ?? scripts.pop();
    assert.ok(script, 'published route script');
    const document = {
      head:{insertAdjacentHTML(){}}, activeElement:null,
      createElement(tag) { return new RouteNode(tag, this); },
    };
    body = document.body = new RouteNode('body', document);
    document.currentScript = {parentNode:body, parentElement:body, replaceWith(){}, remove(){}};
    const context = vm.createContext({
      document, location, navigation, history, URL, crypto, console, performance, structuredClone, setTimeout,
      Element:RouteNode, CSS:routeCSS, matchMedia:routeMedia,
      requestAnimationFrame(){}, scrollTo(){}, addEventListener(){}, scrollX:0, scrollY:0,
      MutationObserver: class { observe() {} disconnect() {} takeRecords(){return [];} },
      getComputedStyle:() => ({visibility:'visible'}),
    });
    document.scrollingElement = body;
    context.self = context.window = context;
    const arrays = vm.runInContext('Array.prototype', context);
    for (const name of ['findLastIndex', 'some']) {
      const search = arrays[name];
      arrays[name] = function(predicate, receiver) {
        const first = this[0];
        if (!inspectLive || !Array.isArray(first) || first.length !== 6 || typeof first[0] !== 'number')
          return search.call(this, predicate, receiver);
        return search.call(this, (row, i, rows) => {
          inspectLive(name, row);
          return predicate.call(receiver, row, i, rows);
        });
      };
    }
    for (const opening of scripts) vm.runInContext(opening, context);
    vm.runInContext(mutate ? mutate(script) : script, context);
  }
  await boot(0);
  return {
    jump, boot, entries,
    script: () => script,
    inspect(saved, live) { inspectSaved = saved; inspectLive = live; },
    async click(...ids) {
      for (const id of ids) {
        body.querySelector(`[data-testid=${id}]`).click();
        await Promise.resolve();
      }
    },
    async link(url) {
      let handler;
      emit('navigate', {
        canIntercept:true, hashChange:false, downloadRequest:null, navigationType:'push',
        destination:{url:new URL(url, location).href},
        intercept(options) { handler = options.handler; },
        preventDefault() { assert.fail('the published link must be accepted'); },
      });
      assert.equal(typeof handler, 'function', 'the published router intercepts the link');
      history.pushState(null, '', url);
      await handler();
    },
    check(stack, position, urls, count = 0) {
      const values = fixture === 'scalar'
        ? {count:Number(body.querySelector('[data-testid=count]').textContent)}
        : {mounted:body.querySelectorAll('[data-testid=mounted]').map(node => node.textContent)};
      assert.deepEqual({
        stack:entries[index].state.router.stack.map(row => row[2]), index,
        urls:entries.map(row => row.url), length:entries.length,
        address:location.pathname, values,
      }, {stack, index:position, urls, length:urls.length, address:urls[position],
        values:fixture === 'scalar' ? {count} : {mounted:stack}});
    },
  };
}

async function redoWork(mode, fixture, depth, mutate) {
  const page = await carrier(mode, fixture, mutate);
  const otherTabs = ['twoTabs','tabScroll'].includes(fixture);
  await page.click(...Array(depth + 1).fill('more'));
  assert.equal(page.entries.length, depth + 2, 'every generated push made an entry');
  const saved = index => page.entries[index].state.router.stack;
  const original = structuredClone(saved(depth));
  const fresh = saved(depth + 1).at(-1)[0];
  async function count(action) {
    let rows = 0;
    const live = {selected:0, other:0};
    page.inspect((_, state) => {
      const router = state?.router;
      if (!router) return state;
      const stack = router.stack;
      router.stack = new Proxy(stack, {
        get(target, key) {
          if (typeof key === 'string' && /^\d+$/.test(key) && +key < target.length - 1) rows++;
          return target[key];
        },
      });
      return state;
    }, (method, row) => {
      if (method === 'findLastIndex' || row[3] === 'home') live.selected++;
      else live.other++;
    });
    const start = performance.now();
    try { await action(); } finally { page.inspect(null); }
    return {rows, live, ms:performance.now() - start};
  }
  await page.jump(depth - 1);
  const jump = await count(() => page.jump(depth + 1));
  assert.equal(jump.rows, 0, 'unequal stacks read zero recorded ancestors');
  assert.notEqual(saved(depth + 1).at(-1)[0], fresh, 'a long jump resolves by URL');
  await page.jump(depth - 1);
  const redo = await count(() => page.jump(depth));
  assert.equal(redo.rows, depth, 'a matching traversal compares each ancestor once');
  assert.deepEqual(redo.live, {selected:otherTabs ? 2 * depth : depth, other:otherTabs ? 1 : 0},
    'a matching traversal checks the selected stack and the selected other-tab helper');
  assert.deepEqual(saved(depth), original, 'redo preserves every recorded visit and its address');
  const push = await count(() => page.click('more'));
  assert.equal(push.rows, 0, 'an authored push compares no recorded ancestors');
  return {mode, fixture, depth, jump, redo, push};
}

async function differentParentWork(mode, depth, mutate) {
  const page = await carrier(mode, 'twoTabs', mutate);
  await page.click('otherTab', ...Array(depth).fill('more'), 'homeTab', 'more', 'more');
  const forward = page.entries.length - 1, recorded = page.entries[forward].state.router;
  assert.equal(recorded.tabs.find(([name]) => name === 'other')[1].length, depth + 1, 'each inactive visit was accepted');
  const destination = recorded.stack.at(-1);
  await page.jump(forward - 1);
  await page.click('change-parent');
  let inactive = 0;
  page.inspect(null, (_, visit) => { if (visit[3] === 'other') inactive++; });
  const start = performance.now();
  try { await page.jump(forward); } finally { page.inspect(null); }
  const actual = page.entries[forward].state.router.stack;
  assert.equal(actual.at(-2)[2], '/b', 'Forward keeps the changed parent');
  assert.equal(actual.at(-1)[2], destination[2], 'Forward resolves the recorded address');
  assert.notEqual(actual.at(-1)[0], destination[0], 'a mismatched parent rules out the recorded id');
  assert.equal(inactive, 0, 'a mismatched parent reads zero inactive visits');
  return {mode, depth, inactive, ms:performance.now() - start};
}

for (const mode of ['release', 'development']) {
  test(`redo scans only the equal-length ancestors (${mode})`, async () => {
    for (const fixture of ['scalar', 'pushOnly', 'mounted', 'twoTabs', 'tabScroll']) for (const depth of [8, 64])
      console.info('ROUTE_REDO_WORK', JSON.stringify(await redoWork(mode, fixture, depth)));
    const length = 'saved.length===stack.length+1';
    const compare = '&&stack.every((e,i)=>{const v=saved[i];return v?.[0]===e[0]&&v?.[2]===e[2];})';
    const tooEarly = source => once(once(source, '&&'+length, ''), compare, compare+'&&'+length);
    for (const depth of [8, 64]) {
      await assert.rejects(() => redoWork(mode, 'scalar', depth, tooEarly), error =>
        error.code === 'ERR_ASSERTION' && error.message.startsWith('unequal stacks read zero recorded ancestors') &&
          error.actual === depth);
      console.info('ROUTE_REDO_WORK_SEED', JSON.stringify({mode, depth, refused:depth}));
    }
  });

  test(`a different parent skips inactive visits (${mode})`, async () => {
    const prefix = '&&stack.every((e,i)=>{const v=saved[i];return v?.[0]===e[0]&&v?.[2]===e[2];})';
    const tabs = '&&!out.tabs.some(([,rows])=>rows.some(visit=>visit[0]===id))';
    const earlyScan = source => once(once(source, tabs, ''), prefix, tabs + prefix);
    for (const depth of [8, 64]) {
      console.info('ROUTE_REDO_PREFIX_WORK', JSON.stringify(await differentParentWork(mode, depth)));
      await assert.rejects(() => differentParentWork(mode, depth, earlyScan), error =>
        error.code === 'ERR_ASSERTION' && error.message.startsWith('a mismatched parent reads zero inactive visits') &&
        error.actual === depth + 1);
      console.info('ROUTE_REDO_PREFIX_SEED', JSON.stringify({mode, depth, refused:depth + 1}));
    }
  });

  test(`only several roots select the other-tab URL lookup (${mode})`, async () => {
    const urlLookup = "out.tabs.find(t=>t[1].at(-1)?.[2]===d.url)";
    assert.ok(!(await carrier(mode, 'mounted')).script().includes(urlLookup), 'one root ships no other-tab URL lookup');
    assert.ok((await carrier(mode, 'twoTabs')).script().includes(urlLookup), 'two roots select the other-tab URL lookup');
  });

  test(`a 64-entry jump retains only the root and destination (${mode})`, async () => {
    const page = await carrier(mode);
    await page.click(...Array(64).fill('more'));
    const urls = ['/', ...Array.from({length:64}, (_, i) => '/item/'+i)];
    page.check(urls, 64, urls);
    for (let repeat = 0; repeat < 100; repeat++) {
      await page.jump(0);
      page.check(['/'], 0, urls);
      await page.jump(64);
      page.check(['/', '/item/63'], 64, urls);
    }
  });

  test(`a jump reads no saved ancestors on a top-ID miss (${mode})`, async () => {
    const page = await carrier(mode);
    await page.click(...Array(48).fill('more'));
    const urls = ['/', ...Array.from({length:48}, (_, i) => '/item/'+i)];
    page.check(urls, 48, urls);
    await page.jump(0);
    const stack = page.entries[48].state.router.stack;
    stack.unshift(...Array(8193 - 48).fill([10000, 'item', '/item/old', 'home', ['old']]));
    let reads = 0, top = 0;
    page.inspect((i, state) => {
      if (i !== 48 || state.router.stack.length !== 8194) return state;
      state.router.stack = new Proxy(state.router.stack, {
        get(target, key) {
          if (key === String(target.length - 1)) top++;
          else if (typeof key === 'string' && /^\d+$/.test(key)) reads++;
          return target[key];
        },
      });
      return state;
    });
    await page.jump(48);
    page.check(['/', '/item/47'], 48, urls);
    assert.ok(top > 0, 'the receipt reads the padded destination stamp');
    assert.equal(reads, 0, 'saved ancestors read by the receipt');
  });

  for (const start of [0, 1]) test(`fresh activation uses a live ancestor or a new ID (${mode}, entry ${start})`, async () => {
    const page = await carrier(mode, 'mounted');
    await page.click('a', 'b', 'a', 'c');
    await page.link('/a');
    const urls = ['/', '/a', '/b', '/a', '/c', '/a'];
    page.check(['/', '/a', '/b', '/a'], 5, urls);
    const { stack, next } = page.entries[5].state.router;
    await page.boot(start);
    await page.jump(3);
    page.check(['/', '/a'], 3, urls);
    assert.equal(page.entries[3].state.router.stack.at(-1)[0], start === 1 ? stack[1][0] : next);
    await page.jump(4);
    await page.jump(5);
    page.check(['/', '/a'], 5, urls);
    await page.click('back');
    page.check(['/'], 0, urls);
  });
}
