import {expect, test} from 'bun:test';
import {copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');

async function checkPhotoPaging(page, counter) {
  const photo = page.getByTestId('photo');
  const y = Math.round((await photo.boundingBox()).y) + 50;
  const cdp = await page.context().newCDPSession(page);
  const touch = (type, ...xs) => cdp.send('Input.dispatchTouchEvent', {
    type, touchPoints: xs.map((x, id) => ({id, x, y})),
  });
  const movePhoto = async pinch => {
    await touch('touchStart', 210);
    await touch('touchMove', 190);
    await touch('touchMove', 145);
    if (pinch) {
      await touch('touchStart', 145, 205);
      await touch('touchMove', 145, 265);
      await page.waitForFunction(el => el.getBoundingClientRect().width === 560,
        await photo.elementHandle(), {timeout:5000});
      await touch('touchMove', 145, 205);
    }
    await touch('touchEnd');
    await photo.evaluate(el => Promise.all(el.getAnimations().map(a => a.finished)));
    expect(await photo.evaluate(el => getComputedStyle(el).touchAction)).toBe('none');
  };
  // Each drag travels 45 px after recognition. Only the pinch changes the resting offset.
  await movePhoto(false);
  await counter(0, 'drag -20');
  await movePhoto(true);
  await counter(0, 'pinch -20');
  await movePhoto(false);
  await counter(0, 'drag 35');
}

test('mounted gestures preserve photo paging and child clicks through keyed and conditional updates', async () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-taps-'));
  let browser, server, site;
  try {
    copyFileSync(resolve(root, 'apps/hello/app.json'), resolve(app,'app.json'));
    copyFileSync(resolve(import.meta.dir, 'fixtures/mounted-taps.contract'), resolve(app,'app.contract'));
    const env = process.env;
    const build = (out, dev, environment) => Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web',
      'build', app, '--out', out, ...(dev ? ['--dev'] : []), '--json'], {cwd:root,env:environment});
    const missing = build(resolve(app,'missing'), false, {...env, EXACT_WEB_MOTION_WASM:resolve(app,'absent.wasm')});
    expect(missing.exitCode).not.toBe(0);
    expect(missing.stdout.toString()).toContain('EXACT_WEB_MOTION_WASM');
    expect(existsSync(resolve(app,'missing/index.html'))).toBe(false);
    const unrelated = resolve(app, 'unrelated.wasm');
    writeFileSync(unrelated, Uint8Array.of(0,97,115,109,1,0,0,0));
    const invalid = build(resolve(app,'invalid'), false, {...env, EXACT_WEB_MOTION_WASM:unrelated});
    expect(invalid.exitCode).not.toBe(0);
    expect(invalid.stdout.toString()).toContain('motion runtime export');
    server = Bun.serve({hostname:'127.0.0.1',port:0,fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(site,path === '/' ? 'index.html' : path === '/settings/editor' ? 'settings/editor/index.html' : path.slice(1))));
    }});
    browser = await suiteBrowser();
    for (const dev of [false,true]) {
      site = resolve(app, dev ? 'development' : 'release');
      const result = build(site, dev, env);
      expect(result.exitCode, result.stdout.toString()).toBe(0);
      expect(WebAssembly.validate(readFileSync(resolve(site,'motion.wasm')))).toBe(true);
      const page = await browser.newPage({hasTouch:true}), errors=[];
      page.on('pageerror', e => errors.push(e.message));
      try {
        await page.goto(new URL(dev ? 'settings/editor' : '/',server.url).href);
        const ready = id => page.waitForFunction(id => !!document.querySelector('[data-testid="'+id+'"]')?.$gestureDetach, id, {timeout:5000});
        const taps = (id,n) => page.getByTestId(id).evaluate((el,n) => {
          for (let i=0;i<n;i++) for (const type of ['pointerdown','pointerup']) {
            el.dispatchEvent(new PointerEvent(type,{pointerId:1,pointerType:'touch',clientX:10,clientY:10,bubbles:true}));
          }
        },n);
        const counter = async (n,name) => {
          expect(await page.getByTestId('count').textContent()).toBe(String(n));
          expect(await page.getByTestId('last').textContent()).toBe(name);
        };
        await ready('photo');
        await checkPhotoPaging(page, counter);
        await ready('always');
        await taps('always',2); await counter(1,'always');
        await page.getByRole('button',{name:'Toggle'}).click(); await ready('later');
        await taps('later',1);
        await page.getByRole('button',{name:'Toggle'}).click();
        await page.getByRole('button',{name:'Toggle'}).click(); await ready('later');
        await taps('later',1); await counter(1,'always');
        await taps('later',1); await counter(2,'later');
        await taps('b',1);
        await page.getByRole('button',{name:'Swap'}).evaluate(button => button.click());
        await taps('b',1); await counter(3,'b');
        await taps('b',1);
        await page.getByRole('button',{name:'Replace'}).click(); await ready('c');
        await taps('c',1); await counter(3,'b');
        await taps('c',1); await counter(4,'c');

        await ready('swipe');
        const button = page.getByRole('button', {name:'Increment'});
        await button.click();
        await counter(5,'click');
        await button.press('Enter');
        await counter(6,'click');
        const drag = async (first, end) => {
          await button.hover({position:{x:40,y:30}});
          const {x,y} = await button.boundingBox();
          await page.mouse.down();
          await page.mouse.move(x+first,y+30);
          await page.mouse.move(x+end,y+30);
          await page.mouse.up();
        };
        await drag(41,42);
        await counter(7,'click');
        await drag(52,150);
        await counter(8,'swipe');
        // The first move can already be outside the container.
        await drag(400,510);
        await counter(9,'swipe');
        await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide')));
        await taps('always',2); await counter(9,'swipe');
        expect(errors).toEqual([]);
      } finally { await page.close(); }
    }
  } finally { await browser?.close(); server?.stop(true);rmSync(app,{recursive:true,force:true}); }
}, 60000);

test('preview publication checks origin and sandbox before emitting a page', () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-preview-policy-'));
  try {
    const cli = webPublisher(process.env.EXACT_BIN);
    const origin = 'https://preview.example';
    const other = 'https://other.example';
    const list = {origins:[other, origin]};
    const manifest = {app:{id:'dev.exact.previews', name:'Editor'}};
    const cases = [
      ['src=url sandbox=""', undefined, 'Set web_previews.origin'],
      ['src="https://preview.example/"', undefined, 'literal sandbox'],
      ['src="https://preview.example/" sandbox="allow-top-navigation"', undefined, 'sandbox tokens'],
      ['src=url sandbox="allow-scripts" message=ready', {origin}, 'readiness messages need'],
      ['src=url sandbox="" navigate=went', {origin}, 'Remove `navigate=`'],
      ['src="https://other.example/" sandbox=""', {origin}, 'origin declared'],
      ['src=url sandbox=""', {origin:origin + '/path'}, 'canonical HTTPS'],
      ['src=url sandbox=""', {origin, ...list}, 'manifest'],
      ['src=url sandbox=""', {}, 'manifest'],
      ['src=url sandbox=""', {origins:[]}, 'manifest'],
      ['src=url sandbox=""', {origins:[origin, other + '/path']}, 'canonical HTTPS'],
      ['src=url sandbox=""', {origins:[origin, 'http://other.example']}, 'canonical HTTPS'],
      ['src=url sandbox=""', {origins:[origin, 'https://*.example']}, 'canonical HTTPS'],
      ['src=url sandbox=""', {origins:[origin, 8]}, 'manifest'],
      ['src="https://unlisted.example/" sandbox=""', list, 'origin declared'],
      ['src="https://preview.example/" sandbox=""', list, null, origin],
      ['src="https://other.example/" sandbox=""', list, null, other],
      ['src=url sandbox=""', {origin}, null, origin],
      ['src="http://preview.example/" sandbox=""', undefined, 'absolute HTTPS'],
      ['src="data:text/html,hi" sandbox="" frame-sizing="content-height"', undefined, 'absolute HTTPS'],
      ['src="https://preview.example/" sandbox="" frame-sizing="fit"', undefined, 'frame-sizing'],
      ['src="https://preview.example/" sandbox="" frame-sizing=url', undefined, 'frame-sizing'],
      ['"Message" frame-sizing="auto"', undefined, 'iframe', null, 'text'],
      ['src="https://preview.example/" sandbox="" frame-sizing="content-height"', list, null, origin],
      ['src=url sandbox="" frame-sizing="auto"', {origin}, null, origin],
      ['src="https://preview.example/" sandbox="allow-scripts" title="Proof"', undefined, null],
    ];
    for (const [index, [attrs, policy, refusal, expectedOrigin, tag = 'iframe']] of cases.entries()) {
      const site = resolve(app, 'out-' + index);
      writeFileSync(resolve(app, 'app.json'), JSON.stringify({...manifest,
        ...(policy && {web_previews:policy})}));
      writeFileSync(resolve(app, 'app.contract'), `component App:
  state url = "https://preview.example/"
  state value = ""
  action ready(payload: string):
    value = payload
  action went(e: FrameNavigation):
    value = e.destination
  view:
    ${tag} ${attrs}
`);
      const result = Bun.spawnSync([cli,'--static-web','build',app,'--out',site,'--json'], {cwd:root});
      const record = JSON.parse(result.stdout.toString());
      if (refusal) {
        expect(result.exitCode).not.toBe(0);
        if (refusal === 'manifest') {
          expect(record.findings[0].id).toStartWith('manifest-');
        } else {
          expect(record.findings[0].message).toContain(refusal);
        }
        if (refusal === 'canonical HTTPS') expect(record.findings[0].range.file).toBe('app.json');
        expect(existsSync(resolve(site,'index.html'))).toBe(false);
      } else {
        expect(result.exitCode, JSON.stringify(record.findings)).toBe(0);
        const html = readFileSync(resolve(site,'index.html'), 'utf8');
        expect(html).toContain('frame-src ' + (expectedOrigin ?? origin) + '"');
        const bound = attrs.startsWith('src=url ');
        expect(html).toContain(bound ? '<exact-preview' : '<iframe');
        if (attrs.includes('frame-sizing="content-height"')) {
          expect(html).toContain('frame-sizing:content-height');
          expect(html).not.toContain('<script');
        } else {
          expect(html).not.toContain('frame-sizing');
          if (bound) expect(readFileSync(resolve(site,'exact-preview.mjs'), 'utf8')).not.toContain('.part.add(');
        }
        if (!policy) {
          expect(html).toContain('title="Proof"');
          expect(html).toContain('sandbox="allow-scripts"');
        }
        expect(existsSync(resolve(site,'exact-preview.mjs'))).toBe(bound);
      }
    }
  } finally {
    rmSync(app, {recursive:true, force:true});
  }
});

test('sandboxed previews size and deliver readiness only from the current document', async () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-previews-'));
  let site = resolve(app, 'out');
  let browser, editor, preview, secondPreview, unlisted;
  try {
    editor = Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(site, path === '/' ? 'index.html' : path.slice(1))));
    }});
    const servePreview = () => Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
      const path = new URL(request.url).pathname;
      if (['/initial', '/selected', '/message', '/bare'].includes(path)) {
        const parent = path === '/selected' ? 'https://other.example' : editor.url.origin;
        const permission = path === '/bare' ? '' : `content="allow-origins=${parent}"`;
        return new Response(`<!doctype html><meta name="responsive-embedded-sizing" ${permission}>
          <body style="height:480px;margin:0"><script>document.body.style.height="900px"</script>`,
          {headers:{'content-type':'text/html'}});
      }
      return new Response(`<!doctype html><script>
        addEventListener('message', e => {
          if (e.origin !== ${JSON.stringify(editor.url.origin)} || e.source !== parent ||
              e.data !== 'exact-preview-connect' || !e.ports[0]) return;
          const port = e.ports[0];
          port.postMessage(${JSON.stringify(path)});
          addEventListener('pagehide', () => port.postMessage('retired'));
        });
      </script>`, {headers:{'content-type':'text/html'}});
    }});
    preview = servePreview();
    secondPreview = servePreview();
    unlisted = servePreview();
    const origin = preview.url.origin;
    const secondOrigin = secondPreview.url.origin;
    const manifest = {name:'Editor', app:{id:'dev.exact.previews',name:'Editor'}, web_previews:{origins:[origin,secondOrigin]}};
    writeFileSync(resolve(app,'app.json'), JSON.stringify(manifest));
    writeFileSync(resolve(app,'app.contract'), `component App:
  state url = "${origin}/one"
  state secondUrl = "${secondOrigin}/two"
  state first = ""
  state second = "waiting"
  state loads = 0
  action loaded:
    loads = loads + 1
  action one(value: string):
    first = first + "[" + value + "]"
  action two(value: string):
    second = value
  action next:
    url = "${secondOrigin}/next"
  action leave:
    url = "${unlisted.url.origin}/wrong"
  view:
    column:
      iframe src=url sandbox="allow-scripts allow-same-origin allow-forms" title="First" width=320 height=200 load=loaded message=one
      iframe src=secondUrl sandbox="allow-scripts allow-same-origin" title="Second" width=160 height=100 message=two
      text first testId="first"
      text second testId="second"
      text loads testId="loads"
      button "Next" press=next
      button "Leave" press=leave
`);
    const cli = webPublisher(process.env.EXACT_BIN);
    const publish = () => {
      const result = Bun.spawnSync([cli,'--static-web','build',app,'--out',site,'--json'], {cwd:root});
      expect(result.exitCode, result.stdout.toString()).toBe(0);
    };
    publish();
    browser = await suiteBrowser();
    const page = await browser.newPage();
    try {
      await page.goto(editor.url.href);
      const origins = [origin, secondOrigin].sort().join(' ');
      expect(await page.locator('meta[http-equiv="Content-Security-Policy"]').getAttribute('content')).toBe('frame-src ' + origins);
      expect(await page.locator('script[data-preview-origins]').getAttribute('data-preview-origins')).toBe(origins);
      const state = (id, text) => page.waitForFunction(([id,text]) => document.querySelector('[data-testid="'+id+'"]')?.textContent === text, [id,text], {timeout:5000});
      await Promise.all([state('first','[/one]'),state('second','/two')]);
      const frames = page.locator('iframe');
      expect(await frames.count()).toBe(2);
      expect(await frames.evaluateAll(frames => frames.map(f => [f.clientWidth, f.clientHeight]))).toEqual([[320,200],[160,100]]);
      expect(await frames.first().getAttribute('title')).toBe('First');
      expect(await frames.first().getAttribute('sandbox')).toBe('allow-scripts allow-same-origin allow-forms');
      expect(await page.getByTestId('loads').textContent()).toBe('1');
      await page.getByRole('button',{name:'Next'}).click();
      await state('first','[/one][/next]');
      expect(await page.getByTestId('loads').textContent()).toBe('2');
      expect(await page.getByTestId('second').textContent()).toBe('/two');
      await page.getByRole('button',{name:'Leave'}).click();
      await page.locator('exact-preview').first().locator('iframe').waitFor({state:'detached'});
      expect(await page.getByTestId('first').textContent()).toBe('[/one][/next]');
      expect(await page.getByTestId('second').textContent()).toBe('/two');

      await page.goto('about:blank');
      site = resolve(app, 'scalar');
      writeFileSync(resolve(app,'app.contract'), `type Viewport = { pointer: string }
component App:
  resource vp = exactViewport() as shape Viewport
  state url = "${origin}/initial"
  action next:
    url = "${secondOrigin}/selected"
  view:
    column:
      button "Switch project" press=next
      iframe src=url sandbox="" frame-sizing="content-height" max-height=240
      iframe src=url sandbox="" frame-sizing="content-height" display=(url == "${origin}/initial" ? "block" : "none") max-height=190
      column height=200:
        iframe src=url sandbox="" frame-sizing="content-height" height="40%"
        iframe src=url sandbox="" frame-sizing="content-height" display="flex" max-height="40%"
      iframe src="${origin}/message" sandbox="" frame-sizing="content-height"
      iframe src="${origin}/message" sandbox="" frame-sizing="content-height" max-height=210
      iframe src="${origin}/message" sandbox="" frame-sizing="auto"
      iframe src="${origin}/bare" sandbox="" frame-sizing="content-height"
      iframe src="${origin}/selected" sandbox="" frame-sizing="content-height"
      box display="block":
        iframe src=url sandbox="" frame-sizing="content-height" display="unset" width=140 max-height=105
        iframe src=url sandbox="" frame-sizing="content-height" display=(url == "${origin}/initial" ? "unset" : "none") width=140 max-height=105
      column height=200:
        iframe src=url sandbox="" frame-sizing="content-height" display=(vp.pointer == "coarse" ? "block" : "none") max-height="40%"
`);
      publish();
      await page.setViewportSize({width:640, height:2100});
      const at = url => frame => frame.parentFrame() === page.mainFrame() && frame.url() === url;
      await Promise.all([
        page.waitForEvent('framenavigated', at(origin + '/initial')),
        page.goto(editor.url.href),
      ]);
      const heights = expected => page.waitForFunction(expected => {
        const frames = document.querySelectorAll('iframe,exact-preview');
        return frames.length === expected.length && expected.every((height, i) => {
          const host = frames[i];
          const frame = host.shadowRoot?.querySelector('iframe') ?? host;
          return frame.clientHeight === height && host.clientHeight === height &&
            frame.getAttribute('sandbox') === '';
        });
      }, expected, {timeout:5000});
      await heights([240, 190, 80, 80, 480, 210, 150, 150, 150, 105, 105, 0]);
      const cdp = await page.context().newCDPSession(page);
      await cdp.send('Emulation.setTouchEmulationEnabled', {enabled:true});
      await page.waitForFunction(() => matchMedia('(pointer: coarse)').matches);
      expect(await page.locator('exact-preview').evaluateAll(frames => {
        const [first, second, touch] = frames.slice(-3);
        return [first.offsetTop === second.offsetTop, touch.clientHeight,
          touch.shadowRoot.querySelector('iframe').clientHeight];
      })).toEqual([true, 80, 80]);
      await cdp.send('Emulation.setTouchEmulationEnabled', {enabled:false});
      await Promise.all([
        page.waitForEvent('framenavigated', at(secondOrigin + '/selected')),
        page.getByRole('button',{name:'Switch project'}).click(),
      ]);
      await heights([150, 0, 80, 80, 480, 210, 150, 150, 150, 105, 0, 0]);

      site = resolve(app, 'reader');
      writeFileSync(resolve(app,'app.contract'), `routes nav:
  home "/" render=client
  mail "/mail" render=client
component App:
  state url = "${origin}/message"
  action visit(path: string):
    nav = push(nav, path)
  view:
    main navigationKey=top(nav).id.toString() navigate=visit:
      button "Read" press=visit("/mail")
      if top(nav).name == "mail":
        iframe src="${origin}/message" sandbox="" frame-sizing="content-height"
        iframe src=url sandbox="" frame-sizing="content-height" display="block" max-height=235
`);
      publish();
      await page.goto(editor.url.href);
      expect(await page.locator('iframe').count()).toBe(0);
      await page.getByRole('button',{name:'Read'}).click();
      await heights([480, 235]);
    } finally { await page.close(); }
  } finally {
    await browser?.close();
    unlisted?.stop(true);
    secondPreview?.stop(true);
    preview?.stop(true);
    editor?.stop(true);
    rmSync(app, {recursive:true, force:true});
  }
}, 60000);
