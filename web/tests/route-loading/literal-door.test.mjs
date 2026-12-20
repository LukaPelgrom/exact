import assert from 'node:assert/strict';
import {afterAll, beforeAll, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {literalSource} from './admission-fixtures.mjs';
import {clickRoute, inBrowser, publicationCLI, publishLiteral, wrapChunk, writeChunk} from './literal-browser.mjs';

const root = resolve(import.meta.dir, '../../..');
const control = process.env.EXACT_ROUTE_LOADING_MAIN;
const baseline = literalSource({nested: true})
  .replace('        head title="Item" description="An item"\n', '')
  .replace('      text "End" height=1800\n', '')
  .replace('      if top(nav).name == "home"\n', '      if top(nav).name == "home"\n        text "Home" testId="root"\n');
const openLink = '        link href=path("item") testId="open"\n          text "Open item"';
const item = '        text "Item" testId="item"';
const withItemPress = baseline.replace('  action follow', '  state detail = 0\n  action change\n    detail = detail + 1\n  action follow')
  .replace(item, item + '\n        button press=change testId="change"\n          text detail.toString() testId="detail"');
const withMissing = withItemPress.replace('component App', '  notfound render=build\ncomponent App')
  + '      if top(nav).name == "notfound"\n        text "Missing" testId="missing"\n';
const three = withItemPress.replace('component App', '    third "/c" render=build\ncomponent App')
  .replace(item, item + '\n        link href=path("third") testId="third-link"\n          text "Third"')
  + '      if top(nav).name == "third"\n        text "Third page" testId="third"\n';
let browser, work, cli, builds = 0;

beforeAll(async () => {
  assert.ok(control, 'Set EXACT_ROUTE_LOADING_MAIN to the control CLI');
  cli = await publicationCLI();
  work = mkdtempSync(join(root, 'target/literal-door-'));
  browser = await suiteBrowser('chromium');
  assert.ok(browser);
}, 120000);
afterAll(async () => {
  await browser?.close();
  if (work) rmSync(work, {recursive: true, force: true});
});

function build(source, executable = cli, dev = false) {
  const artifact = publishLiteral(work, 'app-' + builds++, source, executable, dev);
  assert.ok(artifact.ok, JSON.stringify(artifact.findings));
  return artifact;
}

const precommit = (site, read, options) => inBrowser(browser, site, 'precommit', read, options);
const paired = async (source, read, select, options) => {
  await precommit(build(source, control), read, options);
  for (const development of [false, true]) {
    const site = build(source, cli, development);
    await precommit(site, read, options);
    if (!development && select !== undefined) assert.equal(!!site.regions, select);
  }
};

const outside = baseline.replace(openLink, openLink + '\n        text "[Outside](/outside)" markup="markdown"');
test('A1 an outside Markdown link preserves the current route and counter', async () => {
  await paired(outside, async ({page, open, documents}) => {
    await open();
    await page.getByTestId('increment').click();
    await page.getByRole('link', {name: 'Outside'}).click({noWaitAfter: true});
    await page.waitForLoadState();
    const settled = await page.evaluate(async () => {
      try { await navigation.transition?.finished; } catch {}
      return {path: location.pathname, value: document.querySelector('[data-testid=count]')?.textContent};
    }).catch(() => ({path: new URL(page.url()).pathname}));
    assert.deepEqual(settled, {path: '/', value: '1'});
    assert.deepEqual(documents, ['/']);
  }, false);
});

test('external paths keep literal regions and leave Markdown links to the browser', async () => {
  const site = publishLiteral(work, 'sibling', outside, cli, false, {external_paths: ['/outside']});
  assert.ok(site.ok, JSON.stringify(site.findings));
  assert.ok(site.regions, 'the local link to /b still selects literal regions');
  await precommit(site, async ({page, open, transfers}) => {
    const requests = [];
    await page.route('**/outside', route => {
      requests.push(route.request().resourceType());
      return route.fulfill({contentType: 'text/html', body: '<h1>Sibling</h1>'});
    });
    await open();
    transfers.length = 0;
    await page.getByRole('link', {name: 'Outside'}).click();
    assert.equal(await page.locator('h1').innerText(), 'Sibling');
    assert.deepEqual(requests, ['document']);
    assert.deepEqual(transfers, []);
  });
});

test('A2 authored carriage returns survive initial paint and a local press', async () => {
  const source = baseline.replace(openLink, openLink + '\n        text "A\\u000DB" testId="raw"');
  await paired(source, async ({page, open}) => {
    await open();
    assert.equal(await page.getByTestId('raw').textContent(), 'A\rB');
    await page.getByTestId('increment').click();
    assert.equal(await page.getByTestId('raw').textContent(), 'A\rB');
  }, false);
});

test('B a view with only the navigation handler and a local counter publishes and follows both links', async () => {
  await paired(baseline, async ({page, open}) => {
    await open('/b');
    await clickRoute(page, 'home', 'root');
    await clickRoute(page, 'open', 'item');
  }, true);
});

test('B two string writes without authored navigation have a consistent admission decision', async () => {
  const source = baseline.replace(' navigationKey=top(nav).id.toString() navigate=follow', '')
    .replace('  action follow(url: string)\n    nav = go(nav, url)\n', '')
    .replace('  action increment\n    count = count + 1', '  state first = ""\n  state second = ""\n  action increment\n    first = "A"\n    second = "B"')
    .replace('text count.toString() testId="count"', 'text first testId="count"\n        text second testId="second"');
  await paired(source, async ({page, open}) => {
    await open();
    await page.getByTestId('increment').click();
    assert.equal(await page.getByTestId('count').textContent(), 'A');
    assert.equal(await page.getByTestId('second').textContent(), 'B');
  }, true);
  assert.deepEqual(build(source).findings, []);
});

function addressCase(path, expected, source, served = () => 'index.html') {
  return async () => {
    for (const executable of [control, cli]) {
      await precommit(build(source, executable), async ({page, open}) => {
        await open(path);
        assert.equal(new URL(page.url()).pathname, path);
        assert.equal(await page.getByTestId(expected).count(), 1);
      }, {document: served});
    }
  };
}

test.todo('Awaited C1 a host serving home at the item URL paints the item view', addressCase('/b', 'item', withItemPress));

for (const [path, document] of [['/nope', 'index.html'], ['/b/', 'b/index.html'], ['/b/index.html', 'b/index.html']]) {
  test.todo('Awaited C1 a notfound route paints Missing at ' + path, addressCase(path, 'missing', withMissing, () => document));
}


test('the authored 404 is available directly and after a live navigation', async () => {
  await paired(withMissing, async ({page, open, documents}) => {
    const response = await open('/nope');
    assert.equal(response.status(), 404);
    await page.getByTestId('missing').waitFor();
    await open();
    await page.evaluate(() => { navigation.navigate('/nope').finished.catch(() => {}); });
    await page.getByTestId('missing').waitFor();
    assert.equal(new URL(page.url()).pathname, '/nope');
    assert.deepEqual(documents, ['/nope', '/']);
  }, true);
});

test.todo('Awaited C2 initial history carries the scope and router stack', async () => {
  await paired(withItemPress, async ({page, open}) => {
    await open();
    for (let i = 0; i < 2; i++) {
      assert.equal(await page.evaluate(() => {
        const state = navigation.currentEntry.getState();
        return typeof state?.scope === 'string' && Array.isArray(state?.router?.stack);
      }), true);
      if (i === 0) await page.getByTestId('increment').click();
    }
  });
});

test.todo('Awaited C2 canonicalization clears the host history state', async () => {
  for (const executable of [control, cli]) {
    await precommit(build(withItemPress, executable), async ({page, open}) => {
      await open('/?tracking=x#part');
      assert.equal(new URL(page.url()).search + new URL(page.url()).hash, '#part');
      assert.equal(await page.evaluate(() => history.state?.host), undefined);
    }, {init: () => history.replaceState({host: true}, '')});
  }
});

test('D1 Back restores focus to the second repeated link', async () => {
  const source = withItemPress.replace(openLink, '        for row in ["One", "Two"] key=row\n          link href=path("item")\n            text row');
  await paired(source, async ({page, open}) => {
    await open();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Two');
    await page.keyboard.press('Enter');
    await page.getByTestId('item').waitFor();
    await page.goBack();
    await page.getByTestId('root').waitFor();
    assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Two');
  }, false);
});

test('D2 a superseded template demand is discarded and can be retried', async () => {
  for (const executable of [control, cli]) {
    // The control aborts a superseded fetch and fetches again; a module load cannot be
    // aborted, so it ends late, changes nothing, and the retry reuses it.
    const modules = executable === cli;
    const site = build(three, executable);
    const first = Promise.withResolvers(), held = Promise.withResolvers();
    let requests = 0;
    try {
      await precommit(site, async ({page, open, documents}) => {
        await open();
        await clickRoute(page, 'open', 'item');
        if (site.regions) {
          const failed = modules ? null : page.waitForEvent('requestfailed', {
            predicate: request => new URL(request.url()).pathname === site.regions.templates.third,
          });
          await page.getByTestId('third-link').click({noWaitAfter: true});
          await first.promise;
          const before = await page.evaluate(() => navigation.currentEntry.getState());
          await clickRoute(page, 'home', 'root');
          if (!modules) assert.match((await failed).failure().errorText, /ABORTED/);
          const departing = await page.evaluate(() => navigation.entries()
            .find(entry => new URL(entry.url).pathname === '/b').getState());
          assert.deepEqual(departing.router, before.router, 'supersession leaves the accepted router record');
          if (modules) {
            const late = page.waitForEvent('requestfinished', {
              predicate: request => new URL(request.url()).pathname === site.regions.templates.third,
            });
            held.resolve(new Response(readFileSync(join(site.out, site.regions.templates.third)),
              {headers: {'content-type': 'text/javascript'}}));
            await late;
            await page.evaluate(() => new Promise(requestAnimationFrame));
            assert.deepEqual([new URL(page.url()).pathname, await page.getByTestId('third').count()], ['/', 0],
              'the late arrival changes nothing');
          }
          await clickRoute(page, 'open', 'item');
        }
        await clickRoute(page, 'third-link', 'third');
        assert.deepEqual(documents, ['/']);
        assert.equal(requests, site.regions ? (modules ? 1 : 2) : 0);
      }, {transfer: path => {
        if (path !== site.regions?.templates.third || ++requests !== 1) return;
        first.resolve();
        return held.promise;
      }});
    } finally { held.resolve(new Response(null, {status: 404})); }
  }
});

const allowed = "script-src 'self' 'unsafe-inline' 'unsafe-eval'";
for (const failure of ['template 404', 'template 204', 'continuation 404', 'blocked fetch', 'bad evaluation', 'missing view', 'throwing view']) {
  test('D3 ' + failure + ' follows the link through a document load', async () => {
    const site = build(withItemPress);
    assert.ok(site.regions);
    const held = Promise.withResolvers();
    let failed = 0;
    try {
      await precommit(site, async ({page, open, documents, transfers}) => {
        await open();
        await page.getByTestId('increment').click();
        await clickRoute(page, 'open', 'item');
        assert.deepEqual(documents, ['/', '/b']);
        if (failure === 'template 404') assert.ok(transfers.includes(site.regions.continuation));
        await page.goBack();
        await page.getByTestId('root').waitFor();
        assert.equal(new URL(page.url()).pathname, '/');
      }, {
        csp: failure === 'blocked fetch' ? "script-src 'unsafe-inline' 'unsafe-eval'" : allowed,
        transfer: path => {
          if (failure === 'template 404' && path === site.regions.continuation) return held.promise;
          const target = failure === 'continuation 404' ? site.regions.continuation : site.regions.templates.item;
          if (path !== target || failure === 'blocked fetch') return;
          failed++;
          if (failure.endsWith('404')) return new Response(null, {status: 404});
          if (failure.endsWith('204')) return new Response(null, {status: 204});
          if (failure === 'bad evaluation') return new Response('throw Error("seed evaluation")');
          if (failure === 'missing view') return new Response('undefined');
          return new Response('()=>{throw Error("seed view")}');
        },
      });
    } finally { held.resolve(new Response(null, {status: 204})); }
    assert.equal(failed > 0, failure !== 'blocked fetch');
  });
}

test('the live door follows a failed template by document and Back restores the departing route', async () => {
  for (const response of [
    () => new Response(null, {status: 404}),
    () => new Response('()=>{throw Error("live view seed")}'),
  ]) {
    const site = build(three);
    assert.ok(site.regions);
    await precommit(site, async ({page, open, documents}) => {
      await open();
      await clickRoute(page, 'open', 'item');
      await clickRoute(page, 'third-link', 'third');
      assert.deepEqual(documents, ['/', '/c']);
      await page.goBack();
      await page.getByTestId('item').waitFor();
      assert.equal(new URL(page.url()).pathname, '/b');
    }, {transfer: path => path === site.regions.templates.third ? response() : undefined});
  }
});

test('a refused first transfer leaves the source record intact until document navigation', async () => {
  const site = build(withItemPress);
  await precommit(site, async ({page, open}) => {
    await open();
    await page.evaluate(() => navigation.updateCurrentEntry({state: {host: 'source'}}));
    await page.getByTestId('increment').click();
    await page.evaluate(() => {
      const arrivals = [];
      navigation.addEventListener('navigate', event => {
        if (new URL(event.destination.url).pathname !== '/b') return;
        arrivals.push([navigation.currentEntry.getState(), document.querySelector('[data-testid=count]').textContent]);
        sessionStorage.setItem('sourceEntries', JSON.stringify(arrivals));
      });
    });
    await clickRoute(page, 'open', 'item');
    const source = [{host: 'source'}, '1'];
    assert.deepEqual(await page.evaluate(() => JSON.parse(sessionStorage.getItem('sourceEntries'))), [source, source]);
  }, {transfer: path => path === site.regions.templates.item ? new Response(null, {status: 404}) : undefined});
});

test('a cold door without warm listeners also follows a failed transfer by document', async () => {
  const site = build(withItemPress.replace(openLink, ''));
  assert.ok(site.regions);
  const home = readFileSync(join(site.out, 'index.html'), 'utf8');
  assert.ok(home.includes('const regionDoor='));
  await precommit(site, async ({page, open, documents}) => {
    await open();
    await page.evaluate(() => { navigation.navigate('/b').finished.catch(() => {}); });
    await page.getByTestId('item').waitFor();
    assert.deepEqual(documents, ['/', '/b']);
  }, {transfer: path => path === site.regions.continuation ? new Response(null, {status: 404}) : undefined});
});

test('development and main can paint the destination under the real connect policy', async () => {
  for (const [executable, development] of [[control, false], [cli, true]]) {
    await precommit(build(withItemPress, executable, development), async ({page, open, documents, transfers}) => {
      await open();
      await clickRoute(page, 'open', 'item');
      assert.deepEqual(documents, ['/']);
      assert.deepEqual(transfers, []);
    }, {csp: allowed + "; connect-src 'none'"});
  }
});

test('D4 an idle page emits no evaluation policy violation', async () => {
  await paired(withItemPress, async ({page, open, documents}) => {
    await open();
    await page.getByTestId('increment').click();
    assert.deepEqual(await page.evaluate(() => globalThis.policyViolations), []);
    await clickRoute(page, 'open', 'item');
    assert.equal(new URL(page.url()).pathname, '/b');
    if (documents.length > 1) assert.deepEqual(documents, ['/', '/b']);
  }, undefined, {csp: true, init: () => {
    globalThis.policyViolations = [];
    addEventListener('securitypolicyviolation', event => policyViolations.push(event.violatedDirective));
  }});
});

test('D the first handoff registers both authored press views before evaluating them', async () => {
  await paired(withItemPress, async ({page, open, documents, errors}) => {
    await open();
    await page.getByTestId('increment').click();
    await clickRoute(page, 'open', 'item');
    await page.getByTestId('change').click();
    assert.equal(await page.getByTestId('detail').textContent(), '1');
    await page.goBack();
    assert.equal(await page.getByTestId('count').textContent(), '1');
    await page.goForward();
    assert.equal(await page.getByTestId('detail').textContent(), '1');
    assert.deepEqual(errors, []);
    assert.deepEqual(documents, ['/']);
  }, true);
});

test('a literal navigation reads and builds each required template once', async () => {
  const readings = [];
  const bound = ({loads, views}, limit) => {
    assert.ok(loads <= limit[0], 'navigation exceeds the transfer bound');
    assert.ok(views <= limit[1], 'navigation exceeds the view bound');
  };
  for (const routes of [8, 64]) {
    const extras = Array.from({length: routes - 3}, (_, i) => `    extra${i} "/extra/${i}" render=build\n`).join('');
    const site = build(three.replace('component App', extras + 'component App'));
    assert.equal(Object.keys(site.regions.templates).length, routes);
    const real = async mode => inBrowser(browser, site, mode, async ({page, open, documents}) => {
      await open();
      await clickRoute(page, 'open', 'item');
      await clickRoute(page, 'third-link', 'third');
      assert.equal(documents.length, mode === 'precommit' ? 1 : 3);
      assert.equal(await page.evaluate(() => globalThis.draws), undefined, 'the release has no counter');
    });
    await real('precommit');
    await real('without-precommit');
    const originals = new Map([...new Set(Object.values(site.regions.templates))]
      .map(path => [path, readFileSync(join(site.out, path), 'utf8')]));
    const observe = async (mode, repeat = false) => {
      for (const [path, text] of originals) {
        const seed = repeat && path === site.regions.templates.third ? 'draws++;view();' : '';
        writeChunk(site.out, path, wrapChunk(text, `return ()=>{${seed}draws++;return view();};`));
      }
      return inBrowser(browser, site, mode, async ({page, open, transfers}) => {
      await open();
      // The cold load's press loader is not a navigation's transfer.
      let previous = [transfers.length, 0];
      const step = async (path, id) => {
        const start = performance.now();
        await page.evaluate(path => { navigation.navigate(path).finished.catch(() => {}); }, path);
        await page.getByTestId(id).waitFor();
        const current = [transfers.length, await page.evaluate(() => globalThis.draws)];
        const [loads, views] = current.map((count, i) => count - previous[i]);
        previous = current;
        return {loads, views, ms: performance.now() - start};
      };
      return [await step('/b', 'item'), await step('/c', 'third'), await step('/b', 'item')];
      }, {init: () => { globalThis.draws = 0; }});
    };
    const joined = await observe('precommit');
    const limits = [[3, 2], [1, 1], [0, 1]];
    joined.forEach((reading, i) => bound(reading, limits[i]));
    assert.deepEqual(joined.map(({loads, views}) => [loads, views]), limits);
    const native = await observe('without-precommit');
    assert.deepEqual(native.map(({loads, views}) => [loads, views]), [[0, 0], [0, 0], [0, 0]]);
    const seeded = await observe('precommit', true);
    assert.equal(seeded[1].views, 2);
    assert.throws(() => bound(seeded[1], limits[1]), /exceeds the view bound/);
    readings.push({routes, joined, native, seeded: seeded[1]});
  }
  console.info('Literal navigation work', JSON.stringify(readings));
}, 30000);
