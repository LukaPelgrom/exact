import {expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');
const fixture = name => readFileSync(resolve(import.meta.dir, 'fixtures/viewport', name + '.contract'), 'utf8');

async function publications(source, manifest, run, files = {}) {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-viewport-'));
  let site, browser, server;
  try {
    writeFileSync(resolve(app, 'app.contract'), source);
    for (const [name, text] of Object.entries(files)) writeFileSync(resolve(app, name), text);
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({name:'Viewport', app:{id:'dev.exact.viewport',name:'Viewport'}, ...manifest}));
    server = Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(site, path === '/' ? 'index.html' : path.slice(1))));
    }});
    browser = await suiteBrowser();
    for (const development of [false, true]) {
      site = resolve(app, development ? 'development' : 'release');
      const p = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app,
        '--out', site, ...(development ? ['--dev'] : [])], {cwd:root});
      expect(p.exitCode, p.stdout.toString()+p.stderr.toString()).toBe(0);
      const page = await browser.newPage({reducedMotion:'no-preference'});
      try { await run(page, server.url.href, site, development); } finally { await page.close(); }
    }
  } finally { await browser?.close(); server?.stop(true); rmSync(app,{recursive:true,force:true}); }
}

test('a routed TypeScript read follows a viewport declared after it', async () => {
  const appTs = 'export async function label(width: number, url: string) { return url + " at " + width }';
  await publications(fixture('routed-source'), {}, async (page, url) => {
    const link = name => page.getByRole('link', {name, exact:true});
    page.setDefaultTimeout(10000);
    await page.setViewportSize({width:600, height:480});
    await page.goto(url);
    await link('/ at 600').waitFor();
    await page.setViewportSize({width:720, height:480});
    await link('/ at 720').click();
    await link('/detail at 720').waitFor();
  }, {'app.ts': appTs});
}, 30000);

test('world and platform observations stay mounted alongside a declared fetch', async () => {
  await publications(fixture('world'), {worlds:{world:'exact-game-vector-swarm'}}, async (page, url) => {
    const requests = [];
    await page.route('https://viewport.example/**', route => {
      requests.push(route.request().url());
      return route.fulfill({json:'ready'});
    });
    await page.addInitScript(() => {
      globalThis.mounts = [];
      globalThis.exact = {gpu:{
        surface: (id, name) => mounts.push([id,name]), destroy: id => mounts.push(['destroy',id]),
      }};
    });
    await page.goto(url);
    await page.waitForFunction(() => document.querySelector('[data-testid=reply]')?.textContent === 'ready' && mounts.length === 1);
    const original = await page.evaluate(() => [...mounts]);
    expect(original[0][1]).toBe('world');
    await page.evaluate(() => exact.surfaceRecord('world', '{"time":23}'));
    expect(await page.getByTestId('hud').textContent()).toBe('23');
    await page.emulateMedia({reducedMotion:'reduce'});
    await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-testid=card]')).transitionDuration === '0s');
    await page.emulateMedia({reducedMotion:'no-preference'});
    await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-testid=card]')).transitionDuration === '0.11s');
    expect(await page.evaluate(() => mounts)).toEqual(original);
    expect(requests).toEqual(['https://viewport.example/label']);
  });
}, 30000);

test('both scope retirement paths release the removed row’s nested viewport cache', async () => {
  for (const labels of [0, 44]) {
    // This page selects fast cleanup in release with local state and at least 48 nodes.
    const source = fixture('keyed-motion') + '      text "x"\n'.repeat(labels);
    await publications(source, {}, async (page, url, site, development) => {
      const file = resolve(site, 'index.html');
      const html = readFileSync(file, 'utf8');
      expect(html.includes('function scopeRetire(old,next){if(!old)')).toBe(labels === 44 && !development);
      const mark = 'const viewportRegions=new Map(),viewportJournals=[];';
      expect(html.split(mark).length).toBe(2);
      writeFileSync(file, html.replace(mark, mark+'globalThis.liveRegions=()=>[...viewportRegions.keys()].sort();'));
      await page.goto(url);
      const select = name => page.getByRole('button',{name,exact:true}).click();
      const keys = () => page.evaluate(() => liveRegions());
      await select('a');
      expect(await page.getByTestId('selected').textContent()).toBe('a');
      const before = await keys();
      expect(before.length).toBe(3);
      await page.emulateMedia({reducedMotion:'reduce'});
      await page.waitForFunction(() => getComputedStyle([...document.querySelectorAll('button')].find(b => b.textContent === 'b')).transitionDuration === '0s');
      await select('b');
      expect(await page.getByTestId('selected').textContent()).toBe('b');
      await select('Count b 0');
      await select('Remove');
      expect(await page.getByRole('button',{name:'Count b 1',exact:true}).count()).toBe(1);
      expect(await page.getByRole('button',{name:'a',exact:true}).count()).toBe(0);
      const after = await keys();
      expect(after.length).toBe(before.length - 1);
      expect(after.every(key => before.includes(key))).toBe(true);
    });
  }
}, 30000);

test('a recycled shelf keeps the books from a component shared with the header', async () => {
  await publications(fixture('shared-shelves'), {}, async (page, url) => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(url);
    const list = page.getByTestId('shelves');
    const row = shelf => list.locator(`[aria-posinset="${shelf + 1}"]`);
    const pick = async shelf => {
      const kept = await row(shelf).getByRole('button', {name:`Book ${shelf}.2`}).evaluate(button => {
        button.click();
        return button.isConnected;
      });
      expect(await page.getByTestId('picked').textContent()).toBe(`${shelf}.2`);
      expect(kept).toBe(true);
      expect(await row(shelf).getByText(`Book ${shelf}.4`).count()).toBe(0);
    };
    await pick(0);
    const slots = await list.evaluateHandle(node => new Set(node.querySelectorAll('[role=listitem]')));
    expect(await row(13).count()).toBe(0);
    for (const shelf of [13, 0]) {
      await list.evaluate((node, y) => new Promise(resolve => {
        node.addEventListener('scroll', () => requestAnimationFrame(resolve), {once:true});
        requestAnimationFrame(() => { node.scrollTop = y; });
      }), shelf * 100);
      expect(errors).toEqual([]);
      const books = row(shelf).locator('[data-testid=books] > *');
      expect(await books.allTextContents()).toEqual([1,2,3,4].map(book => `Book ${shelf}.${book}`));
      expect(await row(shelf).evaluate((node, slots) => slots.has(node), slots)).toBe(true);
      expect(await row(shelf).evaluate(node => node.firstElementChild.offsetHeight)).toBe(100);
      await pick(shelf);
    }
  });
}, 30000);

test('keyboard and display listeners survive a cached hide and retire without an abort error', async () => {
  await publications(`type Viewport = { keyboardHeight: number, displayMode: string }
component App:
  resource viewport = exactViewport() as shape Viewport
  view:
    text (viewport.keyboardHeight == 0 ? viewport.displayMode : "inset")
`, {}, async (page, url) => {
    await page.addInitScript(() => {
      const add = EventTarget.prototype.addEventListener;
      EventTarget.prototype.addEventListener = function(type, listener, options) {
        if (this === visualViewport && type === 'resize') window.keyboardSignal = options.signal;
        if (this instanceof MediaQueryList && this.media.includes('display-mode')) window.displaySignal = options.signal;
        return add.call(this, type, listener, options);
      };
    });
    await page.goto(url);
    await page.getByText('browser', {exact:true}).waitFor();
    const hide = persisted => page.evaluate(persisted => {
      dispatchEvent(new PageTransitionEvent('pagehide', {persisted}));
      return [keyboardSignal, displaySignal].map(signal => signal.aborted ? signal.reason : 'live');
    }, persisted);
    expect(await hide(true)).toEqual(['live', 'live']);
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pageshow', {persisted:true})));
    expect(await hide(false)).toEqual([null, null]);
  });
}, 30000);

test('a page without a canvas observes fractional display density independently of its width', async () => {
  const source = fixture('pixel-ratio');
  await publications(source, {}, async (page, url) => {
    await page.addInitScript(() => {
      const match = window.matchMedia.bind(window), listeners = new Map();
      window.matchMedia = query => {
        const media = match(query);
        if (!query.startsWith('(resolution:')) return media;
        const callbacks = new Set();
        listeners.set(media, callbacks);
        const add = media.addEventListener.bind(media), remove = media.removeEventListener.bind(media);
        media.addEventListener = (kind, callback, options) => {
          if (kind === 'change') callbacks.add(callback);
          return add(kind, callback, options);
        };
        media.removeEventListener = (kind, callback, options) => {
          if (kind === 'change') callbacks.delete(callback);
          return remove(kind, callback, options);
        };
        return media;
      };
      globalThis.resolutionListeners = () => [...listeners.values()].reduce((n, set) => n + set.size, 0);
    });
    const cdp = await page.context().newCDPSession(page);
    const density = async deviceScaleFactor => {
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width:700, height:420, deviceScaleFactor, mobile:false,
      });
      // Headless metrics update the window value before Chromium reevaluates media queries.
      await cdp.send('Emulation.setEmulatedMedia', {features:[{name:'resolution', value:deviceScaleFactor+'dppx'}]});
    };
    await density(1.5);
    await page.goto(url);
    for (const ratio of [1.5, 2.25, 1.75]) {
      await density(ratio);
      await page.waitForFunction(ratio => document.querySelector('[data-testid=ratio]')?.textContent === String(ratio), ratio, {timeout:5000});
      expect(await page.getByTestId('width').textContent()).toBe('700');
      expect(await page.getByTestId('optional').textContent()).toBe(String(ratio));
      expect(await page.evaluate(() => resolutionListeners())).toBe(1);
    }
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide')));
    expect(await page.evaluate(() => resolutionListeners())).toBe(0);
    await density(3);
    expect(await page.getByTestId('ratio').textContent()).toBe('1.75');
  });
  const widthOnly = source.split('\n').filter(line => !line.includes('testId="ratio"') && !line.includes('testId="optional"')).join('\n');
  await publications(widthOnly, {}, async (page, url, site) => {
    const html = readFileSync(resolve(site, 'index.html'), 'utf8');
    expect(html).not.toContain('watchViewportResolution');
    await page.goto(url);
    await page.waitForFunction(() => Number(document.querySelector('[data-testid=width]').textContent) === window.innerWidth);
  });
}, 30000);

test("the body takes the color of the app's root", async () => {
  // Enough script for a release to leave the session out until the first press.
  const lines = Array.from({length:60}, (_, i) => `        text \`Line ${i}: \${night ? "dark" : "light"}\``);
  await publications(`routes nav:
  home "/"
  about "/about"

component App:
  state night = false
  action follow(url: string):
    nav = go(nav, url)
  action flip:
    night = !night
  view:
    column testId="root" navigationKey=\`\${top(nav).id}\` navigate=follow color-scheme=(night ? "dark" : "light") background-color=(night ? "#102a43" : "#f0b429"):
      if top(nav).name == "home":
        link "About" href="/about"
${lines.join('\n')}
      if top(nav).name == "about":
        text "About us"
      button "Change" press=flip
`, {}, async (page, url) => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    page.setDefaultTimeout(10000);
    const colors = () => page.evaluate(() => [document.body, document.querySelector('[data-testid=root]')].map(n => {
      const {backgroundColor, colorScheme} = getComputedStyle(n);
      return backgroundColor + ' ' + colorScheme;
    }));
    const day = 'rgb(240, 180, 41) light', night = 'rgb(16, 42, 67) dark';
    await page.goto(url);
    expect(await colors()).toEqual([day, day]);
    await page.getByRole('button', {name:'Change'}).click();
    await page.getByText('Line 0: dark').waitFor();
    expect(await colors()).toEqual([night, night]);
    await page.getByRole('link', {name:'About'}).click();
    await page.getByText('About us').waitFor();
    expect(await colors()).toEqual([night, night]);
    await page.getByRole('button', {name:'Change'}).click();
    await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-testid=root]')).colorScheme === 'light');
    expect(await colors()).toEqual([day, day]);
    expect(errors).toEqual([]);
  });
}, 30000);

const groundTheme = `forma ground

axes
  tone = day | night

theme
  paper = #f0b429 scheme=fixed
    when tone=night: #102a43
`;

const backgrounds = page => page.evaluate(() => [document.body, document.querySelector('[data-testid=root]')]
  .map(node => getComputedStyle(node).backgroundColor));

test('the page resolves the background in the root’s own mode', async () => {
  await publications(`component App:
  state night = false
  action flip:
    night = !night
  view:
    column testId="root" -exact-mode=(night ? "tone=night" : "tone=day") background-color="paper":
      button "Change" press=flip
      text (night ? "Night" : "Day")
      column background-color="paper":
        text "First"
      column background-color="paper":
        text "Second"
`, {}, async (page, url) => {
    await page.goto(url);
    expect(await backgrounds(page)).toEqual(['rgb(240, 180, 41)', 'rgb(240, 180, 41)']);
    for (const [label, color] of [['Night', 'rgb(16, 42, 67)'], ['Day', 'rgb(240, 180, 41)']]) {
      await page.getByRole('button').click();
      await page.getByText(label).waitFor();
      expect(await backgrounds(page)).toEqual([color, color]);
    }
    await page.addStyleTag({content:'body{background-color:#123456}'});
    await page.getByRole('button').click();
    await page.getByText('Night').waitFor();
    expect(await backgrounds(page)).toEqual(['rgb(18, 52, 86)', 'rgb(16, 42, 67)']);
  }, {'app.forma':groundTheme});
}, 30000);

test('a window mode changes the page background with a full-width root', async () => {
  await publications(`component App:
  action flip:
    setMode("tone", "night")
  view:
    column width="100%" testId="root" background-color="paper":
      button "Change" press=flip
`, {}, async (page, url, site, development) => {
    if (!development) expect(readFileSync(resolve(site, 'index.html'), 'utf8')).not.toContain('MutationObserver');
    await page.goto(url);
    await page.getByRole('button').click();
    await page.waitForFunction(() => document.body.dataset.exactMode === 'tone=night');
    expect(await backgrounds(page)).toEqual(['rgb(16, 42, 67)', 'rgb(16, 42, 67)']);
  }, {'app.forma':groundTheme});
}, 30000);

const clear = 'rgba(0, 0, 0, 0)';

test('a pinned root can clear and restore a system background', async () => {
  await publications(`component App:
  state on = false
  action flip:
    on = !on
  view:
    column testId="root" -exact-mode=(on ? "tone=night" : "tone=day") background-color=(on ? "transparent" : "-exact-grouped-background"):
      button (on ? "Restore" : "Clear") press=flip color="light-dark(#000, #fff)"
`, {}, async (page, url) => {
    await page.emulateMedia({colorScheme:'light'});
    await page.goto(url);
    const light = 'rgb(242, 242, 247)';
    expect(await backgrounds(page)).toEqual([light, light]);
    await page.getByRole('button', {name:'Clear'}).click();
    const restore = page.getByRole('button', {name:'Restore'});
    await restore.waitFor();
    expect(await backgrounds(page)).toEqual([clear, clear]);
    await restore.click();
    await page.getByRole('button', {name:'Clear'}).waitFor();
    expect(await backgrounds(page)).toEqual([light, light]);
    await page.emulateMedia({colorScheme:'dark'});
    expect(await backgrounds(page)).toEqual(['rgb(0, 0, 0)', 'rgb(0, 0, 0)']);
  }, {'app.forma':groundTheme});
}, 30000);

for (const [what, styles, first, last] of [
  ['color', 'background-color=(on ? "" : "#102a43")', 'rgb(16, 42, 67)', clear],
  ['scheme', 'class=(on ? Plain : Dark) background-color="light-dark(#fff, #102a43)"', 'rgb(16, 42, 67)', 'rgb(255, 255, 255)'],
]) test(`a root that clears its ${what} leaves none on the page`, async () => {
  await publications(`style Dark:
  color-scheme="dark"

style Plain:
  padding=4

component App:
  state on = false
  action flip:
    on = !on
  view:
    column testId="root" ${styles}:
      button (on ? "Restore" : "Clear") press=flip
`, {}, async (page, url) => {
    await page.emulateMedia({colorScheme:'light'});
    await page.goto(url);
    expect(await backgrounds(page)).toEqual([first, first]);
    for (const [press, next, color] of [['Clear', 'Restore', last], ['Restore', 'Clear', first]]) {
      await page.getByRole('button', {name:press}).click();
      await page.getByRole('button', {name:next}).waitFor();
      expect(await backgrounds(page)).toEqual([color, color]);
    }
  });
}, 30000);

test('a route background stays inside its pane after navigation', async () => {
  await publications(`routes nav:
  home "/"
  about "/about"

component App:
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=\`\${top(nav).id}\` navigate=follow:
      if top(nav).name == "home":
        column testId="root" background-color="#102a43":
          link "Next" href="/about"
      else:
        column testId="root" background-color="#f0b429":
          text "About"
`, {}, async (page, url) => {
    await page.goto(url);
    expect(await backgrounds(page)).toEqual([clear, 'rgb(16, 42, 67)']);
    await page.getByRole('link').click();
    await page.getByText('About').waitFor();
    expect(await backgrounds(page)).toEqual([clear, 'rgb(240, 180, 41)']);
  });
}, 30000);

test('the page follows a development paint edit without adding an adoption row', async () => {
  await publications(`component App:
  state value = ""
  action change(s: string):
    value = s
  view:
    column testId="root" background-color="#102a43":
      input value=value input=change aria-label="Name"
`, {}, async (page, url, site, development) => {
    if (development) await page.addInitScript(() => { globalThis.exactSessionCold = true; });
    await page.goto(url);
    expect(await backgrounds(page)).toEqual(['rgb(16, 42, 67)', 'rgb(16, 42, 67)']);
    if (development) {
      expect(await page.locator('body > *').count()).toBe(1);
      await page.evaluate(() => {
        const host = document.body.sessionHost;
        const root = host.inspect('root');
        host.setTokens({0:'display:flex;flex-direction:column;background-color:#f0b429ff;'}, [root]);
        host.inspect('root');
      });
      expect(await backgrounds(page)).toEqual(['rgb(240, 180, 41)', 'rgb(240, 180, 41)']);
    }
  });
}, 30000);
