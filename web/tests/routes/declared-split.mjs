import assert from 'node:assert/strict';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { once } from '../support/differential.mjs';
import { routeScripts } from '../support/route-scripts.mjs';
import { apply, facts, run, world, stackOf, topOf } from './model/session.mjs';

const engines = ['chromium', 'firefox', 'webkit'];
const profiles = ['dev', 'release'];
const routes = [['home','/'], ['first','/first','home'], ['second','/second','home'], ['sheet','/sheet','home']];
export function declaredSplitTests({ test, afterAll }) {
  let root;
  const publications = new Map();
  const servers = new Map();
  function serve(name, directory, mutate) {
    if (servers.has(name)) return servers.get(name);
    const scripts = routeScripts();
    const server = Bun.serve({
      hostname: '127.0.0.1', port: 0,
      async fetch(req) {
        const url = new URL(req.url);
        if (url.pathname.startsWith('/regions/')) return scripts.region(directory, url.pathname);
        const file = Bun.file(join(directory, url.pathname, 'index.html'));
        if (!await file.exists()) return new Response('', { status: 404 });
        const headers = { 'content-type': 'text/html' };
        if (url.searchParams.has('cold')) headers['content-security-policy'] = "script-src 'none'";
        const body = mutate ? scripts.edit(directory, await file.text(), mutate) : file;
        return new Response(body, { headers });
      },
    });
    servers.set(name, server);
    return server;
  }

  function fixtures(variant = '') {
    if (!publications.has(variant)) publications.set(variant, publish(variant));
    return publications.get(variant);
  }

  async function publish(variant) {
    if (variant) await fixtures();
    else root = await mkdtemp(join(tmpdir(), 'exact-split-'));
    const args = variant ? ['declared_split_regression_publication', '--', '--ignored'] : ['declared_split_has_separate_top_markup'];
    const child = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-web-routes-check', ...args], {
      env: { ...process.env, EXACT_DECLARED_SPLIT_SITE: root, EXACT_DECLARED_SPLIT_VARIANT: variant },
      stdout: 'inherit', stderr: 'inherit',
    });
    assert.equal(await child.exited, 0, `${variant || 'split'} fixture publishes in both profiles`);
    for (const profile of profiles) serve(variant + profile, join(root, variant, profile));
  }

  afterAll(async () => {
    for (const server of servers.values()) server.stop(true);
    if (root) await rm(root, { recursive: true, force: true });
  });

  const frames = page => page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));

  async function resizeAndPaint(page, width) {
    await page.setViewportSize({ width, height: 760 });
    await frames(page);
  }
  async function backAndPaint(page) {
    await page.goBack();
    await frames(page);
  }
  async function paneFacts(page) {
    return page.locator('[data-route-top]').evaluateAll(panes => panes.map(pane => {
      const shown = getComputedStyle(pane).visibility === 'visible' && pane.getClientRects().length > 0;
      return { top: pane.dataset.routeTop === 'true', shown, interactive: shown && !pane.closest('[inert]') };
    }));
  }

  async function withPage(engine, width, check) {
    await fixtures();
    const browser = await suiteBrowser(engine);
    try {
      const page = await browser.newPage({ viewport: { width, height: 760 } });
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await check(page, errors);
    } finally { await browser.close(); }
  }

  function regressionTest(variant, width, title, check, browsers = ['chromium']) {
    for (const engine of browsers) for (const profile of profiles) {
      const suffix = engine === 'chromium' ? profile : engine + '/' + profile;
      test(`declared split ${title}/${suffix}`, async () => {
        await fixtures(variant);
        const {url} = servers.get(variant + profile);
        await withPage(engine, width, (page, errors) => check(page, url, errors));
      }, 45_000);
    }
  }

  regressionTest('viewport', 900, `activates a viewport document`, async (page, url, errors) => {
    const response = await page.goto(new URL('/first', url).href);
    assert.equal(response.status(), 200, 'the publication serves the document');
    await frames(page);
    assert.deepEqual(errors, [], 'the split script runs without throwing');
    assert.equal(await page.locator('#panel-home').getAttribute('data-route-top'), 'true');
    assert.equal(await page.locator('#panel-other').getAttribute('data-route-top'), 'false');
  });

  regressionTest('list-press', 900, `activates the shown list's sole press handler`, async (page, url) => {
    await page.goto(new URL('/detail', url).href);
    await page.getByTestId('next').click();
    assert.equal(new URL(page.url()).pathname, '/next', 'the cold list button navigates');
    assert.equal(await page.locator('[data-route-top=true][data-testid=detail]').textContent(), 'next');
  });

  regressionTest('root-replace', 899, `keeps the root position on a query replacement`, async (page, url) => {
    await page.goto(url.href);
    const list = page.getByTestId('list-scroll');
    assert.equal(await list.evaluate(node => (node.scrollTop = 127, node.scrollTop)), 127);
    await page.getByTestId('replace-root').click();
    await frames(page);
    assert.equal(new URL(page.url()).search, '?q=new', 'the real root replacement committed');
    assert.equal(await page.getByTestId('root-query').textContent(), 'new');
    assert.equal(await list.evaluate(node => node.scrollTop), 127, 'the root keeps its position');
  }, engines);

  regressionTest('modal-tabs', 900, `ignores modals in another stack`, async (page, url) => {
    const listInteractive = () => page.getByTestId('other-list').evaluate(node => !node.closest('[inert]'));
    await page.goto(url.href);
    await page.getByTestId('open-sheet').evaluate(node => node.click());
    assert.equal(new URL(page.url()).pathname, '/sheet');
    await page.getByTestId('tab-other').click();
    await page.getByTestId('open-detail').evaluate(node => node.click());
    assert.equal(new URL(page.url()).pathname, '/detail');
    const live = await listInteractive();
    await page.goto(new URL('/detail?cold', url).href);
    assert.deepEqual([live, await listInteractive()], [true, true],
      'a modal in another stack leaves the live and cold lists interactive');
  });

  const press = (page, name) => page.getByRole('button', { name, exact: true }).click();
  // The panels that take input, then the one that holds the separator, if there is one.
  async function activePanels(page) {
    await frames(page);
    const separator = page.getByRole('separator');
    if (await separator.count()) await separator.focus();
    return page.evaluate(() => [
      ...[...document.querySelectorAll('[role=tabpanel]')].filter(panel => !panel.inert).map(panel => panel.id),
      document.querySelector('[role=separator]:focus')?.closest('[role=tabpanel]').id,
    ]);
  }

  async function sharedRoot(page, url) {
    await page.goto(url.href);
    for (const name of ['two', 'one']) {
      await press(page, name === 'two' ? 'Two' : 'One');
      const panel = 'panel-' + name;
      assert.deepEqual(await activePanels(page), [panel, panel], 'only the selected tab has a separator');
      const visible = page.locator('[data-testid=press]:visible');
      assert.deepEqual(await visible.evaluateAll(buttons => buttons.map(b => b.closest('[role=tabpanel]').id)),
        [panel], 'only the selected list paints');
      await page.keyboard.press('ArrowRight');
      assert.equal((await visible.boundingBox()).width, 256, 'each tab resizes its own list');
      await visible.click();
      assert.equal(await visible.textContent(), '1', 'each visit has its own count');
    }
  }
  regressionTest('shared-root', 900, 'separates visits to the same list', async (page, url, errors) => {
    await sharedRoot(page, url);
    assert.deepEqual(errors, []);
    await page.goto(new URL('/two?cold', url).href);
    assert.equal(await page.locator('#panel-one').getByTestId('press').isVisible(), false);
    assert.equal((await page.locator('#panel-two').getByTestId('press').boundingBox()).width, 240);
  }, engines);

  regressionTest('shared-stack', 900, 'keeps one panel active without empty content', async (page, url) => {
    await page.goto(new URL('/thing?cold', url).href);
    assert.equal(await page.locator('[data-exact-visit] [data-exact-visit]').count(), 0, 'slot content stays inside its pane');
    assert.equal((await page.locator('#panel-two').getByTestId('press').boundingBox()).width, 240);
    assert.deepEqual(await activePanels(page), ['panel-two', undefined]);
    await page.goto(url.href);
    await press(page, 'Two');
    const visits = page.locator('[data-exact-visit]');
    assert.deepEqual(await visits.evaluateAll(nodes => nodes.map(n => n.dataset.routeTop)), ['false', 'true']);
    await press(page, 'Open');
    assert.deepEqual(await activePanels(page), ['panel-two', 'panel-two']);
    await press(page, 'One');
    assert.deepEqual(await activePanels(page), ['panel-one', undefined]);
  }, engines);

  test('declared split rejects a shared visit id', async () => {
    await fixtures('shared-root');
    const server = serve('same-visit', join(root, 'shared-root', 'release'), source =>
      once(source, 'function patch(parent,rows){', `function patch(parent,rows){
        for(const {attrs} of rows)if(attrs['data-exact-visit']!==undefined)attrs['data-exact-visit']=0;`));
    await assert.rejects(() => withPage('chromium', 900, page => sharedRoot(page, server.url)),
      error => error.code === 'ERR_ASSERTION' && error.message.startsWith('only the selected tab has a separator'));
  }, 45_000);

  regressionTest('field-tab', 900, 'restores width across a form with a field named style', async (page, url, errors) => {
    await page.goto(url.href);
    const list = page.locator('#panel-one').getByTestId('press');
    await page.getByRole('separator').press('ArrowRight');
    assert.equal((await list.boundingBox()).width, 256);
    await press(page, 'Two');
    assert.deepEqual(errors, []);
    const field = page.getByLabel('Search');
    assert.ok(await field.isVisible(), 'the tab switch reaches the form');
    assert.ok(await field.evaluate(input => input.form.style === input));
    await field.fill('draft');
    await press(page, 'One');
    await frames(page);
    assert.deepEqual(errors, []);
    assert.equal((await list.boundingBox()).width, 256, 'the returning list keeps its width');
    await page.reload();
    await frames(page);
    assert.equal((await list.boundingBox()).width, 256, 'the saved width survives a reload');
  }, engines);

  regressionTest('shared-field', 900, 'sizes a submit form as the list', async (page, url, errors) => {
    const form = page.locator('#panel-two > form');
    await page.goto(new URL('/two?cold', url).href);
    assert.equal((await form.boundingBox())?.width, 240);
    await page.goto(url.href);
    await press(page, 'Two');
    assert.deepEqual(errors, []);
    await page.getByRole('separator').press('ArrowRight');
    await form.getByLabel('Search').fill('draft');
    assert.equal((await form.boundingBox()).width, 256);
    await page.reload();
    await frames(page);
    assert.equal((await form.boundingBox()).width, 256, 'the form keeps its width on reload');
    assert.deepEqual(errors, []);
  }, engines);

  for (const variant of ['empty-tabs', 'shared-detail', 'field-tab', 'guarded-tab']) {
    regressionTest(variant, 900, `gives the active tab its input and separator (${variant})`, async (page, url, errors) => {
      let admit;
      const admitted = new Promise(resolve => { admit = resolve; });
      await page.route('https://session.example/check', async route => {
        await admitted;
        await route.fulfill({ headers: { 'access-control-allow-origin': '*' }, json: { ok: true } });
      });
      await page.goto(url.href);
      await frames(page);
      assert.equal((await page.getByTestId('main').boundingBox()).width, 640, 'the tab bar sizes the panels');
      admit();
      for (const [name, count] of [['one', '1'], ['two', '1'], ['one', '2']]) {
        await press(page, name === 'one' ? 'One' : 'Two');
        const counter = page.locator('#panel-' + name).getByTestId('press');
        await counter.waitFor();
        const other = page.locator('#panel-' + (name === 'one' ? 'two' : 'one'));
        assert.equal(await other.getByTestId('press').isVisible(), false, 'the other tab paints nothing');
        assert.deepEqual(await activePanels(page), ['panel-' + name, 'panel-' + name], 'one panel takes input and holds the separator');
        await counter.click({ timeout: 5000 });
        if (await counter.evaluate(node => node.localName === 'button')) assert.equal(await counter.textContent(), count);
        else assert.ok(await counter.evaluate(node => node === document.activeElement));
      }
      if (variant === 'field-tab') {
        await press(page, 'Two');
        await press(page, 'Open');
        assert.deepEqual(await activePanels(page), ['panel-two', 'panel-two'], 'the form stays beside its detail');
      }
      assert.deepEqual(errors, []);
    });
  }

  for (const variant of ['empty-tabs', 'authored-tabs']) {
    regressionTest(variant, 900, `resizes the active tab's split (${variant})`, async (page, url, errors) => {
      await page.goto(url.href);
      const width = name => page.locator(`#panel-${name}>[data-route-top=false]`)
        .evaluate(node => node.getBoundingClientRect().width);
      for (const name of ['one', 'two', 'one']) {
        await press(page, name === 'one' ? 'One' : 'Two');
        await press(page, 'Open');
        assert.deepEqual(await activePanels(page), ['panel-' + name, 'panel-' + name]);
        const before = await width(name);
        await page.keyboard.press('ArrowRight');
        assert.equal(await width(name), before + 16, 'the keyboard resizes the active list');
        const { x, y, height } = await page.getByRole('separator').boundingBox();
        await page.mouse.move(x + 1, y + height / 2);
        await page.mouse.down();
        await page.mouse.move(x + 31, y + height / 2);
        await page.mouse.up();
        assert.equal(await width(name), before + 46, 'a drag resizes the active list');
        // Only the active panel narrows, so its own width has to close the split.
        const panel = page.locator('#panel-' + name);
        await panel.evaluate(node => { node.style.right = '200px'; });
        await frames(page);
        assert.equal(await page.locator('[role=separator]').count(), 0, 'a narrow panel has no separator');
        await panel.evaluate(node => { node.style.right = '0px'; });
        await frames(page);
        assert.equal(await page.locator('[role=separator]').count(), 1, 'one panel holds the separator');
        await press(page, 'Back');
      }
      assert.deepEqual(errors, []);
    });
  }

  regressionTest('flat-tabs', 900, `releases the list of the tab it leaves`, async (page, url) => {
    await page.goto(url.href);
    const lists = () => page.getByTestId('press').evaluateAll(nodes => nodes.map(node =>
      [getComputedStyle(node).visibility, !!node.closest('[inert]')]));
    await press(page, 'Open');
    await press(page, 'Two');
    await frames(page);
    assert.deepEqual(await lists(), [['hidden', true], ['visible', false]]);
    await press(page, 'Open');
    await press(page, 'One');
    await frames(page);
    assert.deepEqual(await lists(), [['visible', false], ['hidden', true]]);
  });

  // WebKit does not focus a slider that is dragged, so no blur ends the drag.
  regressionTest('flat-tabs', 900, `ends a drag in the tab it leaves`, async (page, url) => {
    await page.goto(url.href);
    await press(page, 'Open');
    const level = page.getByLabel('Level');
    const { x, y, height } = await level.boundingBox();
    await page.mouse.move(x + 8, y + height / 2);
    await page.mouse.down();
    await page.mouse.move(x + 120, y + height / 2);
    assert.notEqual(await level.inputValue(), '0');
    await page.getByRole('button', { name: 'Two', exact: true }).evaluate(node => node.click());
    await frames(page);
    assert.equal(await level.inputValue(), '0', 'the list drops the value it never sent');
    await page.mouse.up();
  }, ['chromium', 'webkit']);

  regressionTest('empty-tabs', 900, `observes the active tab with one observer`, async (page, url) => {
    await page.addInitScript(() => {
      const Observer = ResizeObserver;
      window.observers = 0;
      window.ResizeObserver = class extends Observer {
        constructor(run) { super(run); window.observers++; }
      };
    });
    await page.goto(url.href);
    await frames(page);
    const before = await page.evaluate(() => window.observers);
    assert.ok(before > 0);
    for (const name of ['Two', 'One', 'Two']) {
      await press(page, name);
      await frames(page);
    }
    assert.equal(await page.evaluate(() => window.observers), before);
  });

  regressionTest('empty-tabs', 900, `keeps the separator in the active tab through a new root`, async (page, url) => {
    await page.goto(url.href);
    await page.locator('#panel-one').getByTestId('press').click();
    await press(page, 'Renew');
    assert.equal(await page.locator('#panel-one').getByTestId('press').textContent(), '0', 'the root is a new visit');
    assert.deepEqual(await activePanels(page), ['panel-one', 'panel-one']);
  });

  regressionTest('list-wait', 900, `settles a pending restore when its list is covered`, async (page, url) => {
    await page.goto(url.href);
    await page.getByTestId('first-link').click();
    await page.getByTestId('grow-list').click();
    const list = page.getByTestId('list-scroll');
    const detail = page.getByTestId('pane-first').getByTestId('detail-scroll');
    assert.equal(await list.evaluate(node => (node.scrollTop = 320, node.scrollTop)), 320);
    assert.equal(await detail.evaluate(node => (node.scrollTop = 48, node.scrollTop)), 48);
    await page.getByTestId('more').click();
    await backAndPaint(page);
    assert.equal(new URL(page.url()).pathname, '/first');
    await page.reload();
    await frames(page);
    const offsets = () => page.evaluate(() => navigation.currentEntry.getState().scroll?.nodes.map(([, , y]) => y));
    assert.deepEqual(await offsets(), [320, 48], 'the reloaded entry still holds its saved list and detail');
    assert.ok(await list.evaluate(node => node.scrollTop < 320), 'the short list leaves its saved offset waiting');
    assert.equal(await detail.evaluate(node => node.scrollTop), 48);
    await resizeAndPaint(page, 899);
    await detail.focus();
    await page.keyboard.press('End');
    await detail.evaluate(node => new Promise(resolve => {
      function read() {
        if (node.scrollTop === node.scrollHeight - node.clientHeight) resolve();
        else requestAnimationFrame(read);
      }
      requestAnimationFrame(read);
    }));
    const end = await detail.evaluate(node => node.scrollTop);
    assert.ok(end > 48, 'keyboard scrolling reaches a new detail position');
    await page.getByTestId('more').click();
    assert.equal(new URL(page.url()).pathname, '/second');
    assert.deepEqual(await page.evaluate(() => navigation.entries().at(-2).getState().scroll.nodes.map(([, , y]) => y)),
      [end], 'departure captures the detail after the hidden list finishes');
  });

  regressionTest('retained-tab-8', 900, `retains the returning tab's detail scroller`, async (page, url) => {
    await page.goto(url.href);
    await page.getByTestId('first-link').click();
    const detail = page.getByTestId('pane-first').getByTestId('detail-scroll');
    await frames(page);
    assert.equal(await detail.evaluate(node => (node.scrollTop = 230, node.scrollTop)), 230);
    await page.getByTestId('tab-other').evaluate(node => node.click());
    assert.equal(new URL(page.url()).pathname, '/other');
    await page.getByTestId('tab-home').evaluate(node => node.click());
    assert.equal(new URL(page.url()).pathname, '/first');
    await frames(page);
    assert.equal(await detail.evaluate(node => node.scrollTop), 230, 'the returning detail keeps its live position');
  });

  regressionTest('virtual-root', 900, `puts the virtual list in its cold column`, async (page, url) => {
    const geometry = async () => {
      const pane = page.locator('[data-route-list="280"][data-route-top=false]');
      assert.equal(await pane.count(), 1, 'the virtual list mount carries its pane facts');
      const [list, detail] = await Promise.all([pane.boundingBox(), page.getByTestId('detail').boundingBox()]);
      return [list.x, list.width, detail.x, detail.width];
    };
    await page.goto(new URL('/detail?cold', url).href);
    const cold = await geometry();
    assert.deepEqual(cold, [0, 280, 280, 620], 'the virtual cold mount reserves the list column');
    await page.goto(new URL('/detail', url).href);
    await frames(page);
    assert.deepEqual(await geometry(), cold, 'activation preserves both column widths');
  });

  regressionTest('visible-child', 899, `covers a list descendant with authored visibility`, async (page, url) => {
    const readLink = () => page.evaluate(() => {
      const node = document.querySelector('[data-testid=visible-link]');
      if (!node) return null;
      node.focus();
      const box = node.getBoundingClientRect();
      const hit = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
      const clip = getComputedStyle(node.closest('[data-route-list]')).clipPath;
      return [clip, document.activeElement === node, node.contains(hit)];
    });
    await page.goto(new URL('/first?cold', url).href);
    const covered = ['polygon(0px 0px)', false, false];
    assert.deepEqual(await readLink(), covered, 'the cold list clips the link and prevents focus and hits');
    assert.equal(await page.getByTestId('collapsed').evaluate(row => getComputedStyle(row).visibility), 'collapse');
    await page.goto(new URL('/first', url).href);
    await frames(page);
    const link = await readLink();
    if (link) assert.deepEqual(link, covered, 'a retained narrow link stays covered');
    assert.equal(await page.getByTestId('list').evaluate(node => node.inert), true);
    await resizeAndPaint(page, 900);
    assert.deepEqual(await readLink(), ['none', true, true], 'the wide list link can paint and receive input');
  }, engines);

  function paneReaders(profile, seed) {
    return withPage('chromium', 900, async (page, errors) => {
      const server = serve('readers-' + profile + (seed ?? ''), join(root, profile), seed === 'focus'
        ? html => once(html, /node=(?:routeHeading\(r\)|routeHeading\(\)\|\|routeHeading\(r,true\));/,
          "node=r.querySelector('[data-route-list] [data-testid=list-heading]');if(!routeVisible(node))throw Error('seed requires the shown list heading');")
        : seed === 'head' ? html => once(html, "n.closest('[data-route-top=false],[inert]:not([data-route-top])')",
          "n.closest('[inert]')") : undefined);
      const model = run(world({ routes, split: ['home'], width: 900 }), [['cold', '/']]);
      const checkHead = async () => {
        const name = topOf(model.s.nav).route;
        assert.equal(await page.title(), name, 'the live head reader uses the top visit’s title');
        assert.equal(await page.locator('meta[name=description]').getAttribute('content'), name + ' description');
      };
      await page.goto(server.url.href);
      await page.getByTestId('first-link').click();
      apply(model, ['push', '/first']);
      await checkHead();
      await frames(page);
      await page.getByTestId('more').evaluate(node => {
        document.activeElement.blur();
        node.click();
      });
      apply(model, ['focus', 'body']);
      apply(model, ['push', '/second']);
      await checkHead();
      await frames(page);
      const listHeading = page.locator('[data-route-list="280"][data-route-top=false]').getByTestId('list-heading');
      assert.ok(await listHeading.evaluate(node => !node.closest('[inert]') &&
        getComputedStyle(node).visibility === 'visible'), 'the list heading is shown when traversal starts');
      await page.evaluate(() => {
        document.activeElement.blur();
        window.fallbackFocus = [];
        addEventListener('focusin', event => {
          const id = event.target.dataset.testid;
          if (id) window.fallbackFocus.push(id);
        });
      });
      await backAndPaint(page);
      apply(model, ['traverse', -1]);
      const { entry, active, visits } = await page.evaluate(() => ({
        entry: navigation.currentEntry.getState(),
        active: document.activeElement.dataset.testid,
        visits: window.fallbackFocus,
      }));
      assert.deepEqual(errors, [], 'the document reported no page error');
      assert.ok(!entry.focus?.length, 'the returning browser entry has no saved focus');
      const visit = model.s.nav.tabs.flatMap(tab => tab.stack).find(visit => visit.id === model.screen.focus.pane);
      const heading = 'heading-' + visit.route;
      assert.deepEqual([...new Set([...visits, active])], [heading],
        'the real fallback focuses the top pane’s heading');
      await checkHead();
    });
  }

  for (const profile of profiles) test(`declared split reads the live title and fallback focus/${profile}`,
    () => paneReaders(profile), 45_000);

  test('declared split rejects a shown-list heading or title as the top reader', async () => {
    for (const [seed, reason] of [['focus', 'the real fallback focuses'], ['head', 'the live head reader uses']]) {
      await assert.rejects(() => paneReaders('release', seed),
        error => error.code === 'ERR_ASSERTION' && error.message.startsWith(reason));
      console.log(`SEED ${seed} refused: ${reason}`);
    }
  }, 45_000);

  async function tabResetWork(browser, rows, width, profile, seed = false) {
    const name = 'retained-tab-' + rows;
    await fixtures(name);
    const server = serve('work-' + name + profile + seed, join(root, name, profile),
      seed ? html => once(html, 'function* routeScrollReset(selection,skip){',
        'function* routeScrollReset(selection,skip){(function visit(node){if(node.inert||node.hidden)return;for(const child of node.children)visit(child);})(r);') : undefined);
    const page = await browser.newPage({ viewport: { width, height: 760 } });
    try {
      if (profile === 'dev') await page.addInitScript(() => {
        const work = window.tabResetWork = { rows: 0, scrollers: 0, ancestors: 0 };
        const frame = window.requestAnimationFrame.bind(window);
        let measuring = false;
        window.requestAnimationFrame = callback => frame(time => {
          measuring = window.measureTabReset;
          try { callback(time); } finally { measuring = false; }
        });
        const children = Object.getOwnPropertyDescriptor(Element.prototype, 'children');
        Object.defineProperty(Element.prototype, 'children', {
          ...children,
          get() {
            if (measuring && this.dataset?.testid?.startsWith('retained-')) work.rows++;
            return children.get.call(this);
          },
        });
        const parent = Object.getOwnPropertyDescriptor(Node.prototype, 'parentElement');
        Object.defineProperty(Node.prototype, 'parentElement', {
          ...parent,
          get() {
            if (measuring) {
              if (this.dataset?.testid === 'detail-scroll') work.scrollers++;
              work.ancestors++;
            }
            return parent.get.call(this);
          },
        });
      });
      await page.goto(server.url.href);
      await page.getByTestId('first-link').click();
      await frames(page);
      const detail = page.getByTestId('pane-first').getByTestId('detail-scroll');
      assert.equal(await detail.locator('[data-testid^=retained-]').count(), rows);
      assert.equal(await detail.evaluate(node => (node.scrollTop = 230, node.scrollTop)), 230);
      await page.getByTestId('tab-other').evaluate(node => node.click());
      await frames(page);
      assert.equal(new URL(page.url()).pathname, '/other');
      const start = performance.now();
      await page.getByTestId('tab-home').evaluate(node => {
        window.measureTabReset = true;
        node.click();
      });
      await frames(page);
      const ms = +(performance.now() - start).toFixed(2);
      await page.evaluate(() => { window.measureTabReset = false; });
      assert.equal(new URL(page.url()).pathname, '/first');
      assert.equal(await detail.evaluate(node => node.scrollTop), 230, 'the indexed visit keeps its live position');
      if (profile === 'dev') {
        const work = await page.evaluate(() => window.tabResetWork);
        assert.equal(work.rows, 0, 'tab return reads no ordinary detail row');
        assert.equal(work.scrollers, 1, 'tab return considers its one mounted scroller');
        assert.ok(work.ancestors <= 5, 'tab return walks at most five ownership ancestors');
        console.log('split tab reset work', { retained: rows, width, ...work, ms });
      }
    } finally { await page.close(); }
  }

  test('declared split indexes the returning tab’s scroller among retained rows', async () => {
    const browser = await suiteBrowser('chromium');
    try {
      for (const rows of [8, 64]) for (const width of [899, 900]) {
        for (const profile of profiles) await tabResetWork(browser, rows, width, profile);
      }
      await assert.rejects(() => tabResetWork(browser, 64, 900, 'dev', true),
        error => error.code === 'ERR_ASSERTION' && error.message.startsWith('tab return reads no ordinary detail row'));
      console.log('SEED unindexed tab reset refused by the ordinary row bound');
    } finally { await browser.close(); }
  }, 60_000);

  for (const cover of ['hidden', 'inert']) {
    regressionTest('panel-scroll', 900, `retries a saved scroller inside a ${cover} panel`, async (page, url) => {
      await page.goto(url.href);
      await page.getByTestId('first-link').click();
      await frames(page);
      const pane = page.getByTestId('pane-first');
      const scroller = pane.getByTestId('detail-scroll');
      const panel = pane.getByTestId('disclosure');
      assert.equal(await scroller.evaluate(node => (node.scrollTop = 240, node.scrollTop)), 240);
      await pane.getByTestId('more').click();
      assert.equal(new URL(page.url()).pathname, '/second');
      const saved = await page.evaluate(() => {
        const entry = navigation.entries().at(-2);
        return [entry.key, entry.getState().scroll.nodes.map(([, , y]) => y)];
      });
      assert.ok(saved[1].includes(240), 'the previous entry saved the disclosure scroll');
      await scroller.evaluate(node => { node.scrollTop = 0; });
      await panel.evaluate((node, name) => { node[name] = true; }, cover);
      await backAndPaint(page);
      assert.equal(await page.evaluate(() => navigation.currentEntry.key), saved[0]);
      assert.equal(await panel.evaluate((node, name) => node[name], cover), true);
      assert.equal(await scroller.evaluate(node => node.scrollTop), 0);
      await panel.evaluate((node, name) => { node[name] = false; }, cover);
      await frames(page);
      assert.equal(await scroller.evaluate(node => node.scrollTop), 240,
        'revealing the panel completes its saved restore in the current entry');
    });
  }

  async function widthWork(browser, rows, scroll, tabs, profile, seed = false) {
    const name = `law-${rows}-${scroll}-${tabs}`;
    const server = serve(name + profile, join(root, name, profile));
    const page = await browser.newPage({ viewport: { width: 899, height: 760 } });
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    try {
      if (seed) await page.addInitScript(() => {
        const match = window.matchMedia.bind(window);
        window.matchMedia = query => {
          const list = match(query);
          if (query !== '(min-width:900px)') return list;
          const listen = list.addEventListener.bind(list);
          list.addEventListener = (event, call, options) => listen(event, value => {
            call(value);
            if (event === 'change' && value.matches) {
              call({ matches: false });
              call(value);
            }
          }, options);
          return list;
        };
      });
      const work = () => page.evaluate(() => {
        const reading = document.body.turnWork ?? {};
        return [reading.splitRegions ?? 0, reading.splitRows ?? 0, reading.turns ?? 0];
      });
      if (tabs) {
        await page.goto(new URL('/first?cold', server.url).href);
        assert.equal(await page.locator('#panel-home').getAttribute('data-route-top'), 'true',
          'the cold selected stack carries its top');
        assert.equal(await page.locator('#panel-other').getAttribute('data-route-top'), 'false',
          'the cold inactive stack is non-top');
      }
      await page.goto(server.url.href);
      const initial = await work();
      await resizeAndPaint(page, 900);
      assert.deepEqual(await work(), initial, 'a width change with the list already shown does no region work');
      await resizeAndPaint(page, 899);
      assert.deepEqual(await work(), initial);
      await page.getByTestId('first-link').click();
      await page.getByTestId('rename').click();
      assert.equal(await page.getByTestId('list-label').textContent(), 'initial', 'the covered list skips its changed region');
      assert.equal(await page.locator('[data-testid^=retained-]').count(), rows, 'the retained detail has the requested size');
      const before = await work();
      const start = performance.now();
      await resizeAndPaint(page, 900);
      const end = performance.now();
      const [regions, touched, turns] = (await work()).map((value, i) => value - before[i]);
      const listRows = await page.getByTestId('list').locator('[data-k]').count();
      if (profile === 'dev') {
        assert.equal(regions, 1, 'one changed pane is reconsidered per width event');
        assert.ok(touched > 0 && touched <= listRows,
          `resize only patches rows in the changed list (touched ${touched}, present ${listRows}, ${name})`);
      }
      assert.equal(turns, 0, 'resize delivers zero application turns');
      assert.equal(await page.getByTestId('list-label').textContent(), 'updated');
      assert.equal(await page.getByTestId('list').evaluate(node => getComputedStyle(node).visibility), 'visible');
      const after = await work();
      await resizeAndPaint(page, 901);
      await resizeAndPaint(page, 899);
      assert.deepEqual(await work(), after, 'an unchanged width class and narrowing compute no list rows');
      assert.deepEqual(errors, []);
      return { rows, scroll, tabs, regions, touched, listRows, turns, ms: +(end - start).toFixed(2) };
    } finally { await page.close(); }
  }

  test('declared split width work follows the changed list across selections', async () => {
    await fixtures();
    const browser = await suiteBrowser('chromium');
    try {
      for (const rows of [8, 64]) for (const scroll of [false, true]) for (const tabs of [false, true]) {
        console.log('split width work', await widthWork(browser, rows, scroll, tabs, 'dev'));
        await widthWork(browser, rows, scroll, tabs, 'release');
      }
      await assert.rejects(() => widthWork(browser, 8, true, false, 'dev', true), error =>
        error.code === 'ERR_ASSERTION' && error.message.startsWith('one changed pane is reconsidered'));
      console.log('SEED repeated width delivery refused by the region bound');
    } finally { await browser.close(); }
  }, 90_000);

  function waitingScroll(engine, profile, seed = false) {
    return withPage(engine, 899, async page => {
      const server = serve('waiting-' + profile, join(root, 'waiting', profile));
      await page.addInitScript(seed => {
        if (seed) MutationObserver.prototype.takeRecords = () => [];
        // A saved offset can exceed the current extent. A retry measures the pane
        // even when it cannot move any farther.
        const work = window.detailScrollWork = {measures: 0, writes: 0};
        function count(name, method, kind) {
          const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, name);
          Object.defineProperty(Element.prototype, name, {
            ...descriptor,
            [method](...args) {
              if (this.dataset?.testid === 'detail-scroll') work[kind]++;
              return descriptor[method].apply(this, args);
            },
          });
        }
        count('scrollHeight', 'get', 'measures');
        count('scrollTop', 'set', 'writes');
        count('scrollTo', 'value', 'writes');
      }, seed);
      await page.goto(server.url.href);
      await page.getByTestId('first-link').click();
      await page.getByTestId('grow').click();
      const detail = page.getByTestId('pane-first').getByTestId('detail-scroll');
      assert.equal(await detail.evaluate(node => (node.scrollTop = 320, node.scrollTop)), 320);
      await page.getByTestId('more').click();
      await page.getByTestId('pane-second').getByTestId('shrink').click();
      const departed = await page.evaluate(() => window.detailScrollWork.measures);
      await backAndPaint(page);
      assert.ok(await page.evaluate(() => navigation.currentEntry.getState().scroll.nodes
        .some(([, , y]) => y === 320)), 'the real traversal has a saved position');
      assert.ok(await detail.evaluate(node => node.scrollTop) < 320, 'the shorter detail leaves the restore waiting');
      const before = await page.evaluate(() => window.detailScrollWork);
      assert.ok(before.measures > departed, 'the browser checked the saved detail offset against its extent');
      await resizeAndPaint(page, 900);
      assert.deepEqual(await page.evaluate(() => window.detailScrollWork), before,
        'widening the list leaves the waiting detail alone');
      // Simulate arriving content. A pointer press cancels the pending restore (LLP 1172.007.000 I32).
      await page.getByTestId('grow').evaluate(node => node.click());
      await frames(page);
      assert.equal(await detail.evaluate(node => node.scrollTop), 320,
        'real detail content wakes its saved scroll restore');
    });
  }

  test('declared split rejects a resize that wakes detail restoration', async () => {
    await assert.rejects(() => waitingScroll('chromium', 'dev', true), error =>
      error.code === 'ERR_ASSERTION' &&
      error.message.startsWith('widening the list leaves the waiting detail alone') &&
      error.actual.measures > error.expected.measures);
  }, 45_000);

  for (const engine of engines) for (const profile of profiles) {
    test(`declared split width leaves pending detail scroll alone/${engine}/${profile}`,
      () => waitingScroll(engine, profile), 45_000);

    test(`declared split follows the narrow model/${engine}/${profile}`, () =>
      withPage(engine, 899, async (page, errors) => {
        await page.goto(servers.get(profile).url.href);
        await page.getByTestId('first-link').click();
        await frames(page);
        const model = run(world({ routes, split: ['home'] }), [['cold','/'], ['push','/first'], ['frame']]);
        assert.deepEqual(await paneFacts(page), stackOf(model.s.nav).map(({ id }) => facts(model, id)));
        const entries = await page.evaluate(() => ({
          url: location.pathname,
          at: navigation.currentEntry.index,
          entries: navigation.entries().map(entry => {
            const { tab, tabs, next } = entry.getState().router;
            return [new URL(entry.url).pathname, tab, next, tabs.map(([name, stack]) =>
              [name, stack.map(([id, route, url]) => [id, route, url])])];
          }),
        }));
        assert.deepEqual(entries, {
          url: '/first',
          at: model.browser.at,
          entries: model.browser.entries.map(({ url, rec: { router } }) => [
            url, router.tab, router.next, router.tabs.map(({ name, stack }) =>
              [name, stack.map(({ id, route, url }) => [id, route, url])]),
          ]),
        }, 'the narrow publication keeps the model’s address and router records');
        assert.equal(await page.title(), 'first');
        assert.equal(await page.locator('meta[name=description]').getAttribute('content'), 'first description');
        assert.equal(await page.getByTestId('authored-marker').textContent(), '/*split-top{*/');
        assert.deepEqual(errors, []);
      }), 45_000);

    test(`declared split widens only the selected list/${engine}/${profile}`, () =>
      withPage(engine, 899, async (page, errors) => {
        page.setDefaultTimeout(3500);
        const first = new URL('/first', servers.get(profile).url);
        await page.goto(first.href);
        await page.getByTestId('rename').click();
        const before = await page.evaluate(() => JSON.stringify(navigation.currentEntry.getState()));
        await resizeAndPaint(page, 900);
        const model = run(world({ routes, split: ['home'] }), [['cold','/first'], ['width',900]]);
        assert.deepEqual(await paneFacts(page), stackOf(model.s.nav).map(({ id }) => facts(model, id)),
          'the minimum shows the covered list beside the detail');
        const columns = async () => {
          const [list, detail] = await Promise.all(['list','pane-first'].map(id => page.getByTestId(id).boundingBox()));
          assert.equal(list.width, 280, 'the list has its declared width');
          assert.equal(detail.x, list.x + list.width, 'the detail begins at the list edge');
          assert.equal(detail.width, 620, 'the detail fills the space left beside the list');
        };
        await columns();
        if (engine === 'chromium' && profile === 'dev') {
          const list = page.getByTestId('list');
          await list.evaluate(node => node.style.setProperty('box-sizing', 'content-box', 'important'));
          await assert.rejects(columns, error => error.code === 'ERR_ASSERTION' &&
            error.message.startsWith('the list has its declared width'));
          await list.evaluate(node => node.style.setProperty('box-sizing', 'content-box'));
        }
        assert.equal(await page.getByTestId('list-label').textContent(), 'updated', 'widening computes the skipped list');
        assert.equal(await page.evaluate(() => JSON.stringify(navigation.currentEntry.getState())), before);
        assert.equal(await page.title(), 'first', 'the shown list does not name the document');
        await page.getByTestId('list-scroll').evaluate(node => { node.scrollTop = 64; });
        await page.getByTestId('more').click();
        assert.equal(new URL(page.url()).pathname, '/second');
        const savedListEntry = await page.evaluate(() => {
          const entry = navigation.entries().at(-2);
          return [entry.key, entry.getState().scroll.nodes.map(([, , y]) => y)];
        });
        assert.ok(savedListEntry[1].includes(64), 'the departing record includes the shown list scroller');
        await page.setViewportSize({ width: 899, height: 760 });
        await backAndPaint(page);
        assert.equal(new URL(page.url()).pathname, '/first');
        assert.deepEqual(await page.evaluate(() => {
          const entry = navigation.currentEntry;
          return [entry.key, entry.getState().scroll.nodes.map(([, , y]) => y)];
        }), savedListEntry, 'Back restores the exact entry that recorded the shown list');
        await page.locator('[data-route-top=true]').getByTestId('detail-scroll').evaluate(node => { node.scrollTop = 48; });
        await page.getByTestId('more').click();
        const captured = await page.evaluate(() => navigation.entries().at(-2).getState().scroll.nodes.map(([, , y]) => y));
        assert.deepEqual(captured, [48], 'a hidden saved list is finished and the next capture records the detail');
        await resizeAndPaint(page, 900);
        await page.getByTestId('sheet-link').click();
        assert.equal(new URL(page.url()).pathname, '/sheet', 'the shown list receives a gesture');
        assert.deepEqual((await paneFacts(page))[0], { top: false, shown: true, interactive: false }, 'the modal leaves the list painted and inert');
        await resizeAndPaint(page, 899);
        assert.deepEqual((await paneFacts(page))[0], { top: false, shown: false, interactive: false });
        await page.setViewportSize({ width: 900, height: 760 });
        await page.goto(first.href + '?cold');
        const cold = await paneFacts(page);
        assert.deepEqual(cold, stackOf(model.s.nav).map(({ id }) => facts(model, id)), 'the cold style paints both panes');
        await page.addInitScript(() => {
          window.listPaints = [];
          function read() {
            const list = document.querySelector('[data-testid=list]');
            if (list) window.listPaints.push(getComputedStyle(list).visibility);
            if (window.listPaints.length < 8) requestAnimationFrame(read);
          }
          requestAnimationFrame(read);
        });
        await page.goto(first.href);
        await frames(page);
        assert.deepEqual(await paneFacts(page), cold, 'activation preserves cold pane facts');
        const paints = await page.evaluate(() => window.listPaints);
        assert.ok(paints.length >= 2 && paints.every(shown => shown === 'visible'), 'the list paints through activation without being covered');
        assert.deepEqual(errors, []);
      }), 45_000);

    for (const width of [899, 900]) test(`declared split settles focus and scroll/${engine}/${profile}/${width}`, () =>
      withPage(engine, width, async (page, errors) => {
        page.setDefaultTimeout(3500);
        const focus = () => page.evaluate(() => document.activeElement.dataset.testid);
        const scroll = (id, value) => (id === 'detail-scroll'
          ? page.locator('[data-route-top=true]').getByTestId(id) : page.getByTestId(id)).evaluate((node, value) => {
          if (value !== undefined) node.scrollTop = value;
          return node.scrollTop;
        }, value);
        await page.goto(servers.get(profile).url.href);
        await page.getByTestId('first-link').focus();
        await page.keyboard.press('Enter');
        await frames(page);
        assert.equal(await focus(), 'heading-first', 'push lands on the detail heading');
        assert.equal(await scroll('detail-scroll'), 0, 'a fresh detail starts at its origin');
        if (width === 900) assert.equal(await scroll('list-scroll', 72), 72);
        await page.getByTestId('more').evaluate(node => {
          document.activeElement.blur();
          node.click();
        });
        await frames(page);
        assert.equal(await focus(), 'heading-second');
        assert.equal(await scroll('detail-scroll'), 0);
        if (width === 900) assert.equal(await scroll('list-scroll', 134), 134);
        await backAndPaint(page);
        assert.equal(new URL(page.url()).pathname, '/first');
        assert.equal(await focus(), 'heading-first', 'the traversal fallback heading belongs to the top');
        assert.equal(await scroll('detail-scroll'), 0);
        if (width === 900) {
          const stillShown = async () => assert.equal(await scroll('list-scroll'), 134,
            'traversal leaves a still-shown list at its live position');
          await stillShown();
          await scroll('list-scroll', 72);
          await assert.rejects(stillShown, error => error.code === 'ERR_ASSERTION' &&
            error.message.startsWith('traversal leaves a still-shown list'));
          await scroll('list-scroll', 134);
        }
        await backAndPaint(page);
        assert.equal(new URL(page.url()).pathname, '/');
        assert.equal(await focus(), 'first-link', 'Back restores the list control');
        if (width === 900) assert.equal(await scroll('list-scroll'), 134, 'the returning list keeps its still-shown scroller');
        assert.deepEqual(errors, []);
      }), 45_000);
  }
}
