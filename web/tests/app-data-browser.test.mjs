import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { webPublisher } from './support/browser.mjs';
import { suiteBrowser } from '../../tools/browser/launch.mjs';

test('an image-only page renders one error for a missing image after a live mount', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-images-'));
  const site = join(app, 'site');
  let server, page, browser;
  try {
    copyFileSync('apps/hello/app.json', join(app, 'app.json'));
    writeFileSync(join(app, 'app.ts'), 'export function load() { return "Show" }');
    writeFileSync(join(app, 'app.contract'), `component App:
  resource label = load() as shape string
  state shown = false
  state errors = ""
  action show:
    shown = true
  action failed(message: string):
    errors = errors + message + ";"
  view:
    column:
      button press=show:
        text label
      if shown:
        image "/ok.svg" alt="Present" error=failed
        image "/missing.png" alt="Missing" error=failed
      text errors testId="errors"
`);
    const build = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site]);
    expect(build.exitCode, build.stdout.toString() + build.stderr.toString()).toBe(0);
    server = Bun.serve({
      hostname: '127.0.0.1', port: 0,
      fetch(request) {
        const path = new URL(request.url).pathname;
        if (path === '/ok.svg') return new Response('<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>',
          { headers: { 'content-type': 'image/svg+xml' } });
        if (path === '/') return new Response(Bun.file(join(site, 'index.html')));
        if (path.startsWith('/assets/')) return new Response(Bun.file(join(site, path)));
        return new Response(null, { status: 404 });
      },
    });
    browser = await suiteBrowser();
    page = await browser.newPage();
    await page.goto(server.url.href);
    await page.evaluate(() => {
      window.results = [];
      for (const type of ['load', 'error']) document.addEventListener(type, e => {
        if (e.target instanceof HTMLImageElement) window.results.push([e.target.alt, type]);
      }, true);
    });
    await page.getByRole('button', { name: 'Show' }).click();
    await page.waitForFunction(() => window.results.length >= 2);
    expect(await page.evaluate(() => window.results.sort())).toEqual([['Missing', 'error'], ['Present', 'load']]);
    expect(await page.getByTestId('errors').textContent()).toBe('error;');
    expect(readFileSync(join(site, 'index.html'), 'utf8')).not.toContain('mediaErrorCode');
  } finally {
    await page?.context().close();
    await browser?.close();
    server?.stop(true);
    rmSync(app, { recursive: true, force: true });
  }
}, 30000);

const publications = process.env.EXACT_APP_DATA_PRODUCT;
for (const mode of ['release', 'development']) {
  test.skipIf(!publications)(`${mode} shows the first answer with no app call`, async () => {
    const files = new Map([
      ['/', 'index.html'], ['/answer', 'answer/index.html'], ['/404', '404.html'],
    ]);
    const requests = [];
    const site = Bun.serve({
      hostname: '127.0.0.1', port: 0,
      fetch(request) {
        const path = new URL(request.url).pathname;
        requests.push(path);
        const file = files.get(path);
        return file ? new Response(Bun.file(join(publications, mode, file)))
          : new Response(null, { status: 404 });
      },
    });
    const browser = await suiteBrowser();
    try {
      for (const javaScriptEnabled of [false, true]) {
        const page = await browser.newPage({ javaScriptEnabled });
        const errors = [];
        page.on('pageerror', error => errors.push(String(error)));
        try {
          await page.goto(new URL('answer', site.url).href);
          expect(await page.getByTestId('data-answer').textContent()).toBe('6');
          if (mode === 'release') expect(await page.locator('script').count()).toBe(0);
          await page.getByRole('link', { name: 'Quiet page' }).click();
          expect(await page.getByRole('heading').textContent()).toBe('Quiet page');
          await page.getByRole('link', { name: 'Letter count' }).click();
          expect(await page.getByTestId('data-answer').textContent()).toBe('6');
          expect(errors).toEqual([]);
        } finally { await page.context().close(); }
      }
      const documents = ['/answer', '/', '/answer', '/answer'];
      if (mode === 'release') documents.push('/', '/answer');
      expect(requests).toEqual(documents);
    } finally {
      await browser.close();
      site.stop(true);
    }
  }, 15000);
}

test('the published page calls a local TypeScript helper through a Contract resource', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-local-import-'));
  let browser, server, site;
  try {
    copyFileSync('apps/hello/app.json', join(app, 'app.json'));
    writeFileSync(join(app, 'label.ts'), 'export function label(n: number) { return "Gain " + n; }');
    writeFileSync(join(app, 'app.ts'), "import { label } from './label'; export function load(n: number) { return label(n); }");
    writeFileSync(join(app, 'app.contract'), `component App:
  state gain = 1
  resource label = load(gain) as shape string
  action raise:
    gain = gain + 1
  view:
    column:
      text label testId="label"
      button press=raise:
        text "Raise"
`);
    server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(join(site, path === '/' ? 'index.html' : path)));
    }});
    browser = await suiteBrowser();
    for (const development of [false, true]) {
      site = join(app, development ? 'dev' : 'release');
      const build = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site,
        ...(development ? ['--dev'] : [])]);
      expect(build.exitCode, build.stdout.toString() + build.stderr.toString()).toBe(0);
      const page = await browser.newPage();
      try {
        await page.goto(server.url.href);
        const label = page.getByTestId('label');
        await label.filter({hasText: 'Gain 1'}).waitFor();
        await page.getByRole('button', {name: 'Raise'}).click();
        await label.filter({hasText: 'Gain 2'}).waitFor();
      } finally {
        await page.context().close();
      }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(app, {recursive: true, force: true});
  }
}, 60000);

test('a nested press during commit preserves the outer TypeScript answer', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-nested-read-'));
  const browser = await suiteBrowser();
  try {
    copyFileSync('apps/hello/app.json', join(app, 'app.json'));
    writeFileSync(join(app, 'app.ts'), 'export async function read(query: string) { return query + " received" }');
    writeFileSync(join(app, 'app.contract'), `component App:
  state query = "a"
  state tick = 0
  resource answer = read(query) as shape string else empty()
  action ask:
    query = query + "b"
  action bump:
    tick = tick + 1
  view:
    column:
      text answer testId="answer"
      text \`\${tick}\` testId="tick"
      text query testId="query"
      button press=ask testId="ask":
        text "Ask"
      button press=bump testId="bump":
        text "Bump"
`);
    const page = await publishedPage(app, join(app, 'site'), browser);
    await page.getByText('a received', {exact: true}).waitFor();
    const results = await page.evaluate(async () => {
      const get = id => document.querySelector('[data-testid="' + id + '"]');
      let refused = 0;
      const outcomes = [];
      for (const refuse of [false, true]) {
        // A synchronous host callback enters a second turn before the first releases its read.
        Object.defineProperty(get('query'), 'textContent', {
          configurable: true,
          set(value) {
            delete this.textContent;
            this.textContent = value;
            if (refuse) Object.defineProperty(get('tick'), 'textContent', {
              configurable: true,
              set() {
                delete this.textContent;
                refused++;
                throw Error('refuse nested patch');
              },
            });
            get('bump').click();
          },
        });
        get('ask').click();
        await new Promise(requestAnimationFrame);
        outcomes.push(['query', 'tick', 'answer'].map(id => get(id).textContent));
      }
      return {outcomes, refused};
    });
    expect(results).toEqual({
      outcomes: [['ab', '1', 'ab received'], ['abb', '1', 'abb received']],
      refused: 1,
    });
  } finally {
    await browser.close();
    rmSync(app, {recursive: true, force: true});
  }
}, 30000);

test('app source families settle in key order and discard retired answers', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-keyed-app-'));
  const site = join(app, 'site');
  let server, browser, page, held = false;
  try {
    copyFileSync('apps/hello/app.json', join(app, 'app.json'));
    const fixture = readFileSync('apps/web-fixture/src3-items/app.contract', 'utf8');
    const source = fixture.slice(fixture.indexOf('component App:'));
    writeFileSync(join(app, 'app.contract'), source
      .replace('  view:', `  state block = false
  action blockResult:
    block = true
    refresh answers
  action recover:
    block = false
    retry answers
  view:`)
      .replace('text answer testId=',
        'text answer width=(100 / (answer == "refuse" || (block && !pending(answers)) ? 0 : 1)) testId=')
      .replace('    column:', `    column:
      button "Block" press=blockResult testId="block"
      button "Retry" press=recover testId="retry"`));
    writeFileSync(join(app, 'app.ts'), 'export async function read(id: string) { return id + "!" }');
    const build = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site]);
    expect(build.exitCode, build.stderr.toString() + build.stdout.toString()).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/') return new Response(Bun.file(join(site, 'index.html')));
      if (path.startsWith('/assets/') && path.endsWith('.mjs')) {
        const body = held ? 'export function read(id){ return new Promise(resolve => window.calls.push({id,resolve})); }'
          : Bun.file(join(site, path));
        return new Response(body, { headers: { 'Content-Type': 'text/javascript', 'Cache-Control': 'no-store' } });
      }
      return new Response(null, { status: 404 });
    } });
    browser = await suiteBrowser();
    page = await browser.newPage();
    const answers = value => page.waitForFunction(value =>
      document.querySelector('[data-testid=answers]')?.textContent === value, value);
    await page.goto(server.url.href);
    await answers('a!,b!');
    held = true;
    await page.addInitScript(() => { window.calls = []; });
    await page.reload();
    await page.waitForFunction(() => window.calls.length === 2);
    await page.getByTestId('remove').click();
    await page.getByTestId('restore').click();
    await page.waitForFunction(() => window.calls.length === 3);
    expect(await page.evaluate(() => window.calls.map(call => call.id))).toEqual(['a', 'b', 'a']);
    await page.evaluate(() => { window.calls[2].resolve('new'); window.calls[1].resolve('kept'); });
    await answers('new,kept');
    await page.evaluate(async () => { window.calls[0].resolve('stale'); await new Promise(requestAnimationFrame); });
    expect(await page.getByTestId('answers').textContent()).toBe('new,kept');
    await page.getByTestId('refresh').click();
    await page.waitForFunction(() => window.calls.length === 5);
    await page.evaluate(() => { window.calls[3].resolve(17); window.calls[4].resolve('fresh'); });
    await page.waitForFunction(() => document.querySelector('[data-testid=failed]').textContent === 'true');
    expect(await page.getByTestId('pending').textContent()).toBe('false');
    expect(await page.getByTestId('answers').textContent()).toBe('new,fresh');
    await page.getByTestId('refresh').click();
    await page.waitForFunction(() => window.calls.length === 7);
    await page.evaluate(() => { window.calls[5].resolve('refuse'); window.calls[6].resolve('next'); });
    await answers('new,next');
    expect(await page.getByTestId('pending').textContent()).toBe('false');
    expect(await page.getByTestId('failed').textContent()).toBe('true');
    await page.getByTestId('refresh').click();
    await page.waitForFunction(() => window.calls.length === 9);
    await page.evaluate(() => { window.calls[7].resolve('retried'); window.calls[8].resolve('done'); });
    await answers('retried,done');
    expect(await page.getByTestId('failed').textContent()).toBe('false');

    await page.getByTestId('block').click();
    await page.waitForFunction(() => window.calls.length === 11);
    await page.evaluate(async () => {
      window.calls[9].resolve('kept');
      window.calls[10].resolve('blocked');
      await new Promise(requestAnimationFrame);
    });
    await answers('kept,done');
    await page.getByTestId('retry').click();
    await page.evaluate(() => new Promise(requestAnimationFrame));
    expect(await page.evaluate(() => window.calls.slice(11).map(call => call.id))).toEqual(['a', 'b']);
  } finally {
    await page?.close();
    await browser?.close();
    server?.stop(true);
    rmSync(app, { recursive: true, force: true });
  }
}, 90000);

test('pure TypeScript mutation replies use Contract shapes, rollback and continuations', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-app-mutation-'));
  let browser, server, site;
  try {
    copyFileSync('apps/hello/app.json', join(app, 'app.json'));
    const source = `export function label(n: number) { return "hello " + n }
export async function store(item: { text: string }) {
  if (item.text === "invalid") return { text: 7 };
  if (item.text === "throw") throw Error("declined");
  return { text: item.text + " saved" };
}`;
    writeFileSync(join(app, 'app.contract'), `type Note = {
  text: string,
}
source publish(text: string) -> Note:
  url "https://feed.example/publish"
  method "POST"
  body json
component App:
  state choice = "café"
  state landed = 0
  resource greeting = label(landed) as shape string
  mutation saved as shape Note queue refreshes greeting then received
  action received:
    landed = landed + 1
  action edit(value: string):
    choice = value
  action save:
    send saved = store(Note(text=choice))
  action upload:
    send saved = publish(choice)
  action pair:
    send saved = store(Note(text="first"))
    send saved = store(Note(text="last"))
  action refuse:
    send saved = store(Note(text=choice))
    landed = 1 / 0
  view:
    column:
      input aria-label="Choice" value=choice input=edit
      button "Save" press=save
      button "Refuse" press=refuse
      button "Save pair" press=pair
      button "Publish" press=upload
      text greeting testId="greeting"
      text (match saved { case some(n) => n.text, case none => "empty" }) testId="reply"
      match failure(saved):
        some(f):
          text f.code testId="failure"
        none:
          text "ok" testId="failure"
`);
    // A statically visible shape mismatch must stop publication.
    const module = join(app, 'app.ts');
    writeFileSync(module, source);
    const invalid = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app,
      '--out', join(app, 'invalid')]);
    expect(invalid.exitCode).toBe(1);
    expect(invalid.stdout.toString() + invalid.stderr.toString()).toContain('contract-ts-typecheck');

    // A provider can still return malformed data behind its declared type.
    // Exercise the runtime decoder and rollback independently of the checker.
    writeFileSync(module, source.replace('{ text: 7 }', '{ text: 7 } as unknown as { text: string }'));
    browser = await suiteBrowser();
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(join(site, path === '/' ? 'index.html' : path)));
    }});
    for (const development of [false, true]) {
      site = join(app, development ? 'dev' : 'release');
      const build = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site,
        ...(development ? ['--dev'] : [])]);
      expect(build.exitCode, build.stdout.toString() + build.stderr.toString()).toBe(0);
      const page = await browser.newPage();
      try {
        const posted = [];
        await page.route('https://feed.example/publish', async route => {
          posted.push(route.request().postDataJSON());
          await route.fulfill({json: {text: 'published'}});
        });
        await page.goto(server.url.href);
        const greeting = page.getByTestId('greeting');
        const choice = page.getByLabel('Choice');
        const save = page.getByRole('button', { name: 'Save', exact: true });
        await greeting.filter({ hasText: 'hello 0' }).waitFor();
        await page.getByRole('button', { name: 'Refuse' }).click();
        await save.click();
        await greeting.filter({ hasText: 'hello 1' }).waitFor();
        expect(await page.getByTestId('reply').textContent()).toBe('café saved');
        for (const [value, code] of [['invalid', 'shape'], ['throw', 'error']]) {
          await choice.fill(value);
          await save.click();
          await page.getByTestId('failure').filter({ hasText: code }).waitFor();
          expect(await greeting.textContent()).toBe('hello 1');
          expect(await page.getByTestId('reply').textContent()).toBe('café saved');
        }
        await page.getByRole('button', {name: 'Save pair'}).click();
        await greeting.filter({hasText: 'hello 3'}).waitFor();
        expect(await page.getByTestId('reply').textContent()).toBe('last saved');
        await page.getByRole('button', {name: 'Publish'}).click();
        await greeting.filter({hasText: 'hello 4'}).waitFor();
        expect(await page.getByTestId('reply').textContent()).toBe('published');
        expect(posted).toEqual([{text: 'throw'}]);
      } finally { await page.close(); }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(app, { recursive: true, force: true });
  }
}, 30000);

test('a mutation-only page drops superseded and retired TypeScript replies', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-app-mutation-lifetime-'));
  let browser, server, site;
  try {
    copyFileSync('apps/hello/app.json', join(app, 'app.json'));
    writeFileSync(join(app, 'app.ts'), 'export function resolveText(text: string) { return text }');
    writeFileSync(join(app, 'app.contract'), `component App:
  state sends = 0
  mutation saved as shape string
  action save:
    send saved = resolveText(sends.toString())
    sends = sends + 1
  action refuse:
    send saved = resolveText("refused")
    sends = 1 / 0
  view:
    column:
      button "Save" press=save
      button "Refuse" press=refuse
      text (match saved { case some(s) => s, case none => "empty" }) testId="reply"
`);
    server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(join(site, path === '/' ? 'index.html' : path)));
    }});
    browser = await suiteBrowser();
    for (const development of [false, true]) {
      site = join(app, development ? 'dev' : 'release');
      const build = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site,
        ...(development ? ['--dev'] : [])]);
      expect(build.exitCode, build.stdout.toString() + build.stderr.toString()).toBe(0);
      const page = await browser.newPage();
      try {
        // Hold each reply at the ES module boundary so cancellation and retirement have a fixed order.
        await page.route('**/assets/*.mjs', route => route.fulfill({
          contentType: 'text/javascript',
          body: 'export function resolveText(value){ return new Promise(resolve => globalThis.calls.push({value,resolve})) }',
        }));
        await page.goto(server.url.href);
        await page.evaluate(() => { globalThis.calls = []; });
        const save = page.getByRole('button', {name: 'Save'});
        const reply = page.getByTestId('reply');
        await page.getByRole('button', {name: 'Refuse'}).click();
        for (const count of [1, 2]) {
          await save.click();
          await page.waitForFunction(n => calls.length === n, count);
        }
        expect(await page.evaluate(() => calls.map(call => call.value))).toEqual(['0', '1']);
        await page.evaluate(() => calls[1].resolve('newest'));
        await reply.filter({hasText: 'newest'}).waitFor();
        await page.evaluate(() => calls[0].resolve('superseded'));
        await save.click();
        await page.waitForFunction(() => calls.length === 3);
        expect(await reply.textContent()).toBe('newest');
        await page.evaluate(() => {
          dispatchEvent(new PageTransitionEvent('pagehide', {persisted: false}));
          calls[2].resolve('retired');
          return new Promise(resolve => requestAnimationFrame(resolve));
        });
        expect(await reply.textContent()).toBe('newest');
      } finally { await page.close(); }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(app, {recursive: true, force: true});
  }
}, 30000);

test('a typed package write continues only on a valid receipt and refreshes the saved value', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-notes-'));
  const site = join(app, 'site');
  let browser, server;
  try {
    const name = '@fixture/notes';
    const pkg = join(app, 'node_modules', name);
    mkdirSync(join(pkg, 'web'), { recursive: true });
    writeFileSync(join(pkg, 'package.json'), JSON.stringify({
      name, version: '1.0.0', exports: { '.': './exact.json', './web': './web/exact.json' },
    }));
    writeFileSync(join(pkg, 'exact.json'), JSON.stringify({
      name, version: '1.0.0', kind: 'interface', names: [
        { source: 'readNote', answers: 'string', substitute: { default: '' } },
        { send: 'writeNote', options: { title: 'string' }, answers: 'bool', permission: 'none', substitute: { default: true } },
      ],
    }));
    writeFileSync(join(pkg, 'web/exact.json'), JSON.stringify({
      kind: 'implementation', implements: name + '@^1.0', platform: 'web',
      targets: ['web'], sources: { javascript: ['index.js'] },
    }));
    writeFileSync(join(pkg, 'web/index.js'), `export function implementation() {
  let note = 'original', attempts = 0;
  return {
    readNote: () => note,
    async writeNote({title}) {
      if (++attempts === 1) return {error: 'offline'};
      if (attempts === 2) return 'invalid';
      note = title;
      return true;
    },
  };
}`);
    writeFileSync(join(app, 'app.json'), JSON.stringify({ app: { id: 'dev.example.notes', name: 'Notes' }, packages: [name] }));
    writeFileSync(join(app, 'app.ts'), 'export function label() { return "local ready"; }');
    writeFileSync(join(app, 'app.contract'), `use readNote, writeNote from "@fixture/notes"
component App:
  resource note = readNote() as shape string
  resource local = label() as shape string
  mutation receipt as shape bool refreshes note then saved
  state saves = 0
  action saved:
    saves = saves + 1
  action edit:
    send receipt = writeNote(title="updated")
  view:
    column:
      text (failed(note) ? "package offline" : note) testId="package"
      text (failed(local) ? "local offline" : local) testId="local"
      text saves testId="saves"
      match failure(receipt):
        some(f):
          text f.code
        none:
          text "ok"
      button "Save" press=edit
`);
    const build = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site]);
    expect(build.exitCode, build.stdout.toString() + build.stderr.toString()).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(join(site, path === '/' ? 'index.html' : path)));
    }});
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.getByText('original').waitFor();
    for (const answer of ['offline', 'shape', 'updated']) {
      await page.getByRole('button', { name: 'Save' }).click();
      await page.getByText(answer, { exact: true }).waitFor();
      expect(await page.getByTestId('saves').textContent()).toBe(answer === 'updated' ? '1' : '0');
    }
    await page.context().close();
    for (const [blocked, independent, initial, dependent, failed] of [
      ['**/exact-modules.mjs', 'local', 'local ready', 'package', 'package offline'],
      ['**/exact-pkg/*.mjs', 'local', 'local ready', 'package', 'package offline'],
      ['**/assets/app.*.mjs', 'package', 'original', 'local', 'local offline'],
    ]) {
      const view = await browser.newPage();
      const pageErrors = [];
      view.on('pageerror', error => pageErrors.push(error.message));
      try {
        const intercepted = Promise.withResolvers(), release = Promise.withResolvers();
        await view.route(blocked, async route => {
          intercepted.resolve();
          await release.promise;
          await route.abort();
        });
        await view.goto(server.url.href, { waitUntil: 'commit' });
        try {
          await intercepted.promise;
          await view.getByTestId(independent).filter({hasText:initial}).waitFor({timeout:2000});
        } finally { release.resolve(); }
        await view.getByTestId(dependent).filter({hasText:failed}).waitFor({timeout:2000});
        await view.getByRole('button', {name:'Save'}).click();
        const code = independent === 'package' ? 'offline' : 'error';
        await view.getByText(code, {exact:true}).waitFor();
        if (independent === 'package') {
          for (const expected of ['shape', 'updated']) {
            await view.getByRole('button', {name:'Save'}).click();
            await view.getByText(expected, {exact:true}).waitFor();
          }
          expect(await view.getByTestId('saves').textContent()).toBe('1');
        } else {
          expect(await view.getByTestId('saves').textContent()).toBe('0');
          expect(await view.getByTestId('local').textContent()).toBe('local ready');
        }
        expect(pageErrors).toEqual([]);
      } finally { await view.context().close(); }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(app, { recursive: true, force: true });
  }
}, 30000);

async function publishedPage(app, site, browser, {env = process.env, flags = [], init} = {}) {
  const build = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site, ...flags], {env});
  expect(build.exitCode, build.stdout.toString() + build.stderr.toString()).toBe(0);
  const page = await browser.newPage();
  page.setDefaultTimeout(5000);
  await page.route('https://app.test/**', route => {
    const path = new URL(route.request().url()).pathname;
    return route.fulfill({ path: join(site, path === '/' ? 'index.html' : path) });
  });
  if (init) await page.addInitScript(init);
  await page.goto('https://app.test/');
  return page;
}

test('development test hooks read committed values and intercept reads, pages and saves', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-test-hooks-'));
  let browser;
  try {
    mkdirSync(join(app, 'modules/web'), {recursive: true});
    writeFileSync(join(app, 'app.json'), JSON.stringify({
      app: {id: 'dev.example.editor', name: 'Editor'}, modules: ['app-sources'],
      web_settings: {version: 2, slots: {count: {}}},
    }));
    writeFileSync(join(app, 'modules/web/index.mjs'), `export function implementation() {
      return {load: n => 'real ' + n, batch: () => ({token:null}), store: () => 'real save'};
    }`);
    writeFileSync(join(app, 'app.contract'), `type Page = { token: string? }
type Draft = { title: string, tags: string[] }
component App:
  state unshown = "held"
  state count = 0 persist
  state textValue = "" persist
  state selected = some(Draft(title="edit", tags=["one"]))
  derive caption = count == 0 ? "before" : "after"
  derive doubled = count + count
  resource label = load(doubled) as shape string
  resource feed = batch(cursor)
    pages cursor: string
    next page => page.token
    limit 3
    as shape Page
  mutation saved as shape string
  action change:
    let next = count + 1
    count = next
    textValue = "changed"
    selected = none
    send saved = store(next)
  view:
    column:
      if count == 0:
        text caption
      text label
      text textValue
      text feed.length.toString()
      text (match selected { case some(d) => d.title, case none => "empty" })
      text (match saved { case some(s) => s, case none => "waiting" })
      button "Change" press=change
`);
    browser = await suiteBrowser();
    const page = await publishedPage(app, join(app, 'site'), browser, {
      flags: ['--dev', '--test-hooks'],
      init: () => {
        window.calls = [];
        window.__exactSourceCall = (name, args, run) => {
          calls.push([name, args]);
          if (name === 'load' && args[0] === 0) return new Promise(resolve => { window.finish = resolve; });
          if (name === 'store') return 'stub save';
          return run();
        };
      },
    });
    await page.getByText('1', {exact:true}).waitFor();
    await page.waitForFunction(() => typeof window.finish === 'function');
    expect(await page.evaluate(() => {
      const {read, has, pending} = __exactTest;
      read('selected').tags.push('edited by the test');
      return [has('selected'), read('selected'), read('feed'), has('constructor'), read('missing'), pending()];
    })).toEqual([true, {title:'edit', tags:['one']}, [{token:null}], false, undefined, 1]);
    await page.evaluate(() => finish('stub read'));
    await page.getByText('stub read').waitFor();
    await page.getByRole('button', {name:'Change'}).click();
    await page.getByText('real 2').waitFor();
    await page.getByText('waiting').waitFor({state:'detached'});
    expect(await page.evaluate(() => {
      const {read, pending, persistKeys} = __exactTest;
      return {
        state: [read('unshown'), read('caption'), read('count'), read('doubled'), read('selected')],
        replies: [read('label'), read('saved'), pending()],
        stored: [localStorage.getItem(persistKeys.count), localStorage.getItem(persistKeys.textValue)],
        calls: calls.sort(),
      };
    })).toEqual({
      state: ['held', 'after', 1, 2, null],
      replies: ['real 2', 'stub save', 0],
      stored: ['1', '"changed"'],
      calls: [['batch', [null]], ['load', [0]], ['load', [2]], ['store', [1]]],
    });
  } finally {
    await browser?.close();
    rmSync(app, {recursive:true, force:true});
  }
}, 30000);

test('development test hooks can replace a TypeScript answer normally baked into the page', async () => {
  const site = mkdtempSync(join(tmpdir(), 'exact-test-answer-'));
  const browser = await suiteBrowser();
  try {
    const page = await publishedPage('apps/web-fixture/data', join(site, 'out'), browser, {
      flags: ['--dev', '--test-hooks'],
      init: () => {
        window.__exactSourceCall = (name, args, run) => name === 'countLetters' ? 17 : run();
      },
    });
    await page.getByRole('link', {name:'Letter count'}).click();
    await page.getByTestId('data-answer').waitFor();
    await page.waitForFunction(() => __exactTest.pending() === 0);
    expect(await page.getByTestId('data-answer').textContent()).toBe('17');
    expect(await page.evaluate(() => __exactTest.read('answer'))).toBe(17);
  } finally {
    await browser.close();
    rmSync(site, {recursive:true, force:true});
  }
}, 30000);

test('a bundled app source loads its setting on demand and keeps state between calls', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-app-sources-'));
  const site = join(app, 'site');
  let browser;
  try {
    writeFileSync(join(app, 'app.json'), JSON.stringify({
      app: { id: 'org.exact.fixture.data', name: 'Letter count' },
      modules: ['app-sources'], env: [{ name: 'TEST_LETTER', launch: true }, 'TEST_OFFSET'],
    }));
    writeFileSync(join(app, '.env'), 'TEST_LETTER=b\n');
    writeFileSync(join(app, '.env.local'), 'TEST_LETTER="a"\nTEST_OFFSET=9\n');
    writeFileSync(join(app, 'letter.ts'), 'export const letter = import.meta.env.TEST_LETTER ?? "c"');
    writeFileSync(join(app, 'app.ts'), `let calls = 0
export async function countLetters(text: string) {
  const { letter } = await import('./letter.ts')
  return text.split(letter).length - 1 + calls++ + Number(import.meta.env.TEST_OFFSET)
}`);
    writeFileSync(join(app, 'app.contract'), `component App:
  resource answer = countLetters("aaaaaabc") as shape number
  action again:
    refresh answer
  view:
    column:
      text answer testId="answer"
      button "Again" press=again
`);
    browser = await suiteBrowser();
    const env = { ...process.env, TEST_OFFSET: '0' };
    delete env.TEST_LETTER;
    const page = await publishedPage(app, site, browser, {env});
    const answer = page.getByTestId('answer');
    expect(readFileSync(join(site, 'exact-app-modules/index.mjs'), 'utf8')).not.toContain('indexedDB');
    await answer.filter({ hasText: /^6$/ }).waitFor();
    await page.getByRole('button', { name: 'Again' }).click();
    await answer.filter({ hasText: /^7$/ }).waitFor();
    const chunks = await page.evaluate(() => performance.getEntriesByType('resource')
      .filter(entry => entry.name.includes('/exact-app-modules/chunk-')).length);
    expect(chunks).toBe(1);
  } finally {
    await browser?.close();
    rmSync(app, { recursive: true, force: true });
  }
}, 30000);

test('an app stream keeps its identity during refresh and retires on close', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-stream-'));
  const site = join(app, 'site');
  let browser;
  try {
    mkdirSync(join(app, 'modules/web'), { recursive: true });
    writeFileSync(join(app, 'modules/web/index.mjs'), `export function implementation() {
      window.live = new Set();
      return { watch(id, revision) {
        return new ReadableStream({
          start(controller) {
            window.live.add(revision);
            window.reply = text => controller.enqueue({ text, error: '' });
            if (!revision) window.reply(id);
          },
          cancel() { window.live.delete(revision); }
        });
      }};
    }`);
    writeFileSync(join(app, 'app.json'), JSON.stringify({ app: { id: 'dev.example.notes', name: 'Notes' }, modules: ['app-sources'] }));
    writeFileSync(join(app, 'app.contract'), `type Reply = { text: string, error: string }
type Page = { platform: string, navigationType: string, visibilityState: string, onLine: bool }
type Clock = { epochAtZero: number }
type Viewport = { keyboardHeight: number, safeAreaBottom: number, displayMode: string, prefersReducedTransparency: bool }
component App:
  state revision = 0
  state changes = 0
  resource page = exactPage() as shape Page
  resource clock = exactTime() as shape Clock
  resource viewport = exactViewport() as shape Viewport
  derive online = current(page) && page.navigationType != "" && page.onLine && page.visibilityState == "visible" && current(clock) && clock.epochAtZero > 0
  resource reply = watch(revision < 2 ? "first" : "next") with revision when online as shape Reply else empty() transient
  task remember when current(reply) key=reply.text:
    change(countReply)
  action countReply:
    changes = changes + 1
  action step:
    revision = revision + 1
  view:
    column:
      text (current(reply) ? reply.text : "stale")
      text changes
      text (viewport.keyboardHeight == 0 && viewport.safeAreaBottom == 0 && !viewport.prefersReducedTransparency ? viewport.displayMode : "inset")
      button "Next" press=step
`);
    browser = await suiteBrowser();
    const page = await publishedPage(app, site, browser);
    const show = text => page.getByText(text, { exact: true }).waitFor();
    const next = () => page.getByRole('button').click();
    await show('first');
    await show('browser');
    await page.evaluate(() => {
      performance.getEntriesByType = () => [];
      Object.defineProperty(visualViewport, "height", { value: innerHeight - 200 });
      visualViewport.dispatchEvent(new Event("resize"));
    });
    await show("inset");
    await show('1');
    await page.evaluate(() => window.reply('second'));
    await show('second');
    await show('2');
    await next();
    await page.waitForFunction(() => window.live.size === 1 && window.live.has(1));
    await show('second');
    await next();
    await show('stale');
    await page.waitForFunction(() => window.live.has(2));
    await page.evaluate(() => window.reply('new'));
    await show('new');
    await show('3');
    await page.context().setOffline(true);
    await show('stale');
    expect(await page.evaluate(() => window.live.size)).toBe(0);
    await page.context().setOffline(false);
    await page.waitForFunction(() => window.live.has(2));
    await show('stale');
    await page.evaluate(() => window.reply('resumed'));
    await show('resumed');
    await page.evaluate(() => {
      Object.defineProperty(document, 'visibilityState', { value: 'hidden' });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await show('stale');
    expect(await page.evaluate(() => window.live.size)).toBe(0);
  } finally {
    await browser?.close();
    rmSync(app, { recursive: true, force: true });
  }
}, 30000);

async function withPicker(implementation, contract, check) {
  const app = mkdtempSync(join(tmpdir(), 'exact-files-'));
  const site = join(app, 'site');
  let browser;
  try {
    mkdirSync(join(app, 'modules/web'), { recursive: true });
    writeFileSync(join(app, 'app.json'), JSON.stringify({ app: { id: 'dev.example.files', name: 'Files' }, modules: ['app-sources'] }));
    writeFileSync(join(app, 'modules/web/index.mjs'), `await new Promise(resolve => window.enablePicker = resolve);
${implementation}`);
    writeFileSync(join(app, 'app.contract'), contract);
    browser = await suiteBrowser();
    const page = await publishedPage(app, site, browser);
    await check(page, app, readFileSync(join(site, 'index.html'), 'utf8'));
  } finally {
    await browser?.close();
    rmSync(app, { recursive: true, force: true });
  }
}

test.each(['input', 'change', 'input change'])('a hidden file picker reports %s when the same file is chosen twice', async events => {
  const kinds = events.split(' ');
  await withPicker(`export const implementation = () => ({
    pickFiles: files => Array.from(files, f => ({ path: 'picked', name: f.name, type: f.type, size: f.size })),
    saveFile: (path, name) => (window.saved ??= []).push([path, name]),
  });`, `component App:
  state result = ""
  state shown = true
  action toggle:
    shown = !shown
  action pick:
    showPicker("files")
  action receive(kind: string, files: Picked[]):
    match first(files)
      case some(f)
        result = f.name + " " + f.type
        saveFile("files", f.path, kind + " " + f.name)
      case none
  view:
    column:
      button "Attach" press=pick
      button "Toggle picker" press=toggle
      if shown:
        input id="files" aria-label="Files" type="file" multiple=true display="none" ${kinds.map(k => `${k}=receive("${k}")`).join(' ')}
      text result
`, async (page, app, html) => {
    // A file path lets the browser compare choices. A buffer always fires both events.
    writeFileSync(join(app, 'memo.txt'), 'memo');
    async function pick(name) {
      const chooser = page.waitForEvent('filechooser');
      await page.getByRole('button', { name: 'Attach' }).click();
      await (await chooser).setFiles(join(app, name));
    }
    expect(html.includes('dataTransfer')).toBe(false);
    await pick('app.json');
    const toggle = page.getByRole('button', { name: 'Toggle picker' });
    await toggle.click();
    await page.locator('input[type=file]').waitFor({ state: 'detached' });
    await toggle.click();
    // Neither choice can depend on a timer running between them.
    await page.clock.install({ time: new Date(0) });
    await page.clock.pauseAt(new Date(10000));
    await pick('memo.txt');
    expect(await page.locator('#files').inputValue()).toBe('');
    await pick('memo.txt');
    await page.clock.resume();
    await page.waitForFunction(() => typeof window.enablePicker === 'function');
    await page.evaluate(() => window.enablePicker());
    await page.getByText('memo.txt text/plain').waitFor();
    const choice = kinds.map(kind => ['picked', `${kind} memo.txt`]);
    await page.waitForFunction(n => window.saved?.length === n, 2 * choice.length);
    expect(await page.evaluate(() => window.saved)).toEqual([...choice, ...choice]);
  });
}, 30000);

test('a web module can show a MediaSource and picked files through object URLs', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-preview-'));
  let browser;
  try {
    mkdirSync(join(app, 'modules/web'), { recursive: true });
    writeFileSync(join(app, 'modules/web/index.mjs'), `export const implementation = () => ({
      stream() {
        const source = new MediaSource();
        source.addEventListener('sourceopen', () => window.streamOpened = true);
        return URL.createObjectURL(source);
      },
      pickFiles: files => Array.from(files, f => ({ path: URL.createObjectURL(f), name: f.name, type: f.type, size: f.size })),
    });`);
    writeFileSync(join(app, 'app.json'), JSON.stringify({ app: { id: 'dev.example.preview', name: 'Preview' }, modules: ['app-sources'] }));
    writeFileSync(join(app, 'app.contract'), `component App:
  resource clip = stream() as shape string
  state photo = ""
  state sound = ""
  action receive(files: Picked[]):
    match first(files)
      case some(file)
        if file.type == "image/svg+xml":
          photo = file.path
        else:
          sound = file.path
      case none
  view:
    column:
      input aria-label="Files" type="file" change=receive
      if photo != "":
        image photo alt="Photo"
      if sound != "":
        video src=sound
        audio src=sound controls=true
      elif current(clip):
        video src=clip
`);
    browser = await suiteBrowser();
    const page = await publishedPage(app, join(app, 'site'), browser);
    await page.waitForFunction(() => window.streamOpened);
    const pick = (name, mimeType, buffer) => page.getByLabel('Files').setInputFiles({ name, mimeType, buffer });
    await pick('photo.svg', 'image/svg+xml', Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"/>'));
    await page.waitForFunction(() => document.images[0]?.naturalWidth === 20);
    // One second of mono silence at 8,000 unsigned bytes per second.
    const wave = Buffer.alloc(8044, 128);
    wave.write('RIFF', 0);
    wave.writeUInt32LE(8036, 4);
    wave.write('WAVEfmt ', 8);
    wave.writeUInt32LE(16, 16);
    wave.writeUInt16LE(1, 20);
    wave.writeUInt16LE(1, 22);
    wave.writeUInt32LE(8000, 24);
    wave.writeUInt32LE(8000, 28);
    wave.writeUInt16LE(1, 32);
    wave.writeUInt16LE(8, 34);
    wave.write('data', 36);
    wave.writeUInt32LE(8000, 40);
    await pick('sound.wav', 'audio/wav', wave);
    await page.waitForFunction(() => document.querySelector('video')?.duration === 1 && document.querySelector('audio')?.duration === 1);
    expect(await page.locator('img,video,audio').evaluateAll(nodes => nodes.map(node => new URL(node.src).protocol))).toEqual(['blob:', 'blob:', 'blob:']);
  } finally {
    await browser?.close();
    rmSync(app, { recursive: true, force: true });
  }
}, 30000);

test('a file drop reaches only the nearest mounted receiver when the picker loads', async () => {
  await withPicker(`export function implementation() {
    const files = new Map();
    window.picked = [];
    return {
      pickFiles: list => Array.from(list, f => {
        const path = 'doc:/' + (files.size + 1);
        files.set(path, f);
        window.picked.push(f.name);
        return { path, name: f.name, type: f.type, size: f.size };
      }),
      saveFile: (path, name) => (window.saved ??= []).push([files.get(path).name, files.get(path).size, name]),
    }
  }`, `component App:
  state result = ""
  state shown = true
  action toggle:
    shown = !shown
  action got(zone: string, e: DragEvent):
    let detail = zone + " " + e.files.join(",") + " " + e.types.join(",") + " " + e.offsetX.toString() + "," + e.offsetY.toString()
    result = detail + " " + e.clientX.toString() + "," + e.clientY.toString() + (e.shiftKey && !e.ctrlKey && e.altKey && !e.metaKey ? " shift-alt" : "")
    match first(e.files)
      case some(p)
        saveFile("files", p, "copy.txt")
      case none
  view:
    column:
      button "Toggle" height=44 press=toggle
      if shown:
        column padding=10 drop=got("outer"):
          column width=200 height=200 testId="zone" drop=got("inner")
      input type="file" aria-label="Upload"
      text result testId="result"
`, async (page, app, html) => {
    expect(html.includes('target.files')).toBe(false);
    const zone = page.getByTestId('zone');
    const client = await page.context().newCDPSession(page);
    async function drop(names) {
      const box = await zone.boundingBox();
      const x = box.x + 20, y = box.y + 30;
      const files = names.map(name => join(app, name));
      for (const path of files) writeFileSync(path, 'memo');
      for (const type of ['dragEnter', 'dragOver', 'drop']) {
        await client.send('Input.dispatchDragEvent', {
          type, x, y, modifiers: 9, data: { items: [], files, dragOperationsMask: 1 },
        });
      }
      return [x, y];
    }
    await drop(['retired.txt']);
    const toggle = page.getByRole('button', { name: 'Toggle' });
    await toggle.click();
    await zone.waitFor({ state: 'detached' });
    await toggle.click();
    await zone.evaluate(node => {
      for (const type of ['dragover', 'drop']) {
        node.addEventListener(type, e => { window[type] = e.defaultPrevented; }, { once: true });
      }
    });
    const point = await drop(['memo.txt', 'second.txt']);
    expect(await page.evaluate(() => [window.dragover, window.drop])).toEqual([true, true]);
    await page.waitForFunction(() => typeof window.enablePicker === 'function');
    await page.evaluate(() => window.enablePicker());
    await page.waitForFunction(() => window.saved);
    expect(await page.evaluate(() => [window.picked, window.saved])).toEqual([
      ['memo.txt', 'second.txt'], [['memo.txt', 4, 'copy.txt']],
    ]);
    expect(await page.getByTestId('result').textContent()).toBe(`inner doc:/1,doc:/2 Files 20,30 ${point} shift-alt`);
    expect(await zone.evaluate(node => {
      const transfer = new DataTransfer();
      transfer.setData('text/plain', 'a native text edit');
      return ['dragover', 'drop'].map(type =>
        node.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: transfer })));
    })).toEqual([true, true]);
  });
}, 30000);

test('a padded virtual list pins requested keys and observes its outer lane', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-pin-'));
  const site = join(app, 'site');
  let browser;
  try {
    mkdirSync(join(app, 'modules/web'), { recursive: true });
    writeFileSync(join(app, 'modules/web/index.mjs'), `export function implementation() {
      return { load: () => Array.from({length: 100}, (_, i) => String(i)) };
    }`);
    writeFileSync(join(app, 'app.json'), JSON.stringify({ app: { id: 'dev.example.pins', name: 'Pins' }, modules: ['app-sources'] }));
    writeFileSync(join(app, 'app.contract'), `component App:
  resource names = load() as shape string[]
  state pin = "50"
  state shown = false
  action see(e: IntersectionObserverEntry):
    shown = e.isIntersecting
  action next:
    pin = "99"
  view:
    column:
      button "Next" press=next
      column height=180 margin-top=770 intersect=see intersect-margin="320px":
        if shown:
          list virtualized=true height=160 padding="8px" estimated-item-height=(pin == "50" ? 20 : 32) keep-mounted=[some(pin)]:
            for name in names key=name:
              column:
                text name
`);
    browser = await suiteBrowser();
    const page = await publishedPage(app, site, browser);
    const row = id => page.getByText(id, {exact: true});
    await row('50').waitFor({state:'attached'});
    expect(await row('99').count()).toBe(0);
    await page.getByRole('button').click();
    await row('99').waitFor({state:'attached'});
    await row('50').waitFor({state:'detached'});
    await page.waitForFunction(() => document.querySelector('[data-k=window-rail]')?.offsetHeight > 2500);
  } finally {
    await browser?.close();
    rmSync(app, { recursive: true, force: true });
  }
}, 30000);

test('local web head scripts, CSS and install metadata work on an element scroller', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-head-'));
  const site = join(app, 'site');
  let browser;
  try {
    mkdirSync(join(app, 'assets'));
    writeFileSync(join(app, 'assets/skin.css'), '#exact-root [navigationPresentation=modal]{--sheet:yes}');
    writeFileSync(join(app, 'assets/setup.js'), 'window.ready = !!document.getElementById("pane")');
    writeFileSync(join(app, 'assets/icon.svg'), '<svg xmlns="http://www.w3.org/2000/svg"/>');
    writeFileSync(join(app, 'app.contract'), `component App:
  state count = 0
  action step:
    count = count + 1
  view:
    column navigationKey="sheet" navigationPresentation="modal":
      scroll document=false id="pane" height=240:
        button "Next" press=step
        text count
`);
    function build(src) {
      const head = [{ script: { src, defer: true } }, { link: { rel: 'stylesheet', href: '/assets/skin.css' } }];
      writeFileSync(join(app, 'app.json'), JSON.stringify({
        app: { id: 'dev.example.head', name: 'Head' }, host: { web: { head } },
        icons: [{src:'assets/icon.svg'}], start_url: '/', display: 'standalone',
      }));
      return Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site]);
    }
    const result = build('/assets/setup.js');
    expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
    browser = await suiteBrowser();
    const page = await browser.newPage();
    await page.route('https://app.test/**', route => {
      const path = new URL(route.request().url()).pathname;
      return route.fulfill({ path: join(site, path === '/' ? 'index.html' : path) });
    });
    await page.goto('https://app.test/');
    await page.getByRole('button').click();
    expect(await page.evaluate(async () => {
      const css = getComputedStyle(document.getElementById('pane'));
      const info = await (await fetch(document.querySelector('link[rel=manifest]').href)).json();
      const icon = document.querySelector('link[rel=icon]').getAttribute('href');
      return [window.ready, css.overflowY, css.getPropertyValue('--sheet'), info.icons[0].src === icon, info.host];
    })).toEqual([true, 'auto', 'yes', true, undefined]);
    for (const path of ['//host/setup.js', '/assets/../setup.js', '/assets/%2e/setup.js']) {
      expect(build(path).exitCode).not.toBe(0);
    }
  } finally {
    await browser?.close();
    rmSync(app, { recursive: true, force: true });
  }
}, 30000);

test('committed app replies can feed a different read in each direction', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-replies-'));
  const contract = `component App:
  state second = false
  state denied = false
  derive chooseLeft = second && current(right) ? right : "left"
  derive chooseRight = second ? (denied ? "public" : "right") : left
  resource left = echo(chooseLeft, denied) as shape string
  resource right = echo(chooseRight, denied) as shape string
  action next:
    second = true
  action leave:
    denied = true
  view:
    column:
      button "Next" press=next
      button "Leave" press=leave
      text (current(left) && current(right) ? left + "/" + right : "no access")
      text (failed(left) && failed(right) ? "denied" : "")
`;
  let browser;
  try {
    mkdirSync(join(app, 'modules/web'), { recursive: true });
    writeFileSync(join(app, 'modules/web/index.mjs'), `export function implementation() {
      window.calls = [];
      return { echo(text, denied) {
        if (!denied) return text;
        window.calls.push(text);
        throw Error("refused");
      } };
    }`);
    writeFileSync(join(app, 'app.json'), JSON.stringify({ app: { id: 'dev.example.replies', name: 'Replies' }, modules: ['app-sources'] }));
    writeFileSync(join(app, 'app.contract'), contract);
    browser = await suiteBrowser();
    const page = await publishedPage(app, join(app, 'site'), browser);
    await page.getByText('left/left').waitFor();
    await page.getByRole('button', { name: 'Next' }).click();
    await page.getByText('right/right').waitFor();
    await page.getByRole('button', { name: 'Leave' }).click();
    await page.getByText('denied').waitFor();
    expect(await page.getByText('no access').isVisible()).toBe(true);
    expect(await page.getByText('right/right').isVisible()).toBe(false);
    expect(await page.evaluate(() => window.calls.sort())).toEqual(['left', 'public']);

    const blocked = contract
      .replace('echo(chooseLeft, denied)', 'echo(chooseLeft, denied) when !pending(right)')
      .replace('echo(chooseRight, denied)', 'echo(chooseRight, denied) when !pending(left)');
    for (const cyclic of [blocked, blocked.replace(/^  derive .*$/gm, '').replace(/choose(Left|Right)/g, '"x"')]) {
      writeFileSync(join(app, 'app.contract'), cyclic);
      const build = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', join(app, 'cyclic')]);
      expect(build.exitCode).not.toBe(0);
      expect(build.stdout.toString() + build.stderr.toString()).toContain('cycle');
    }
  } finally {
    await browser?.close();
    rmSync(app, {recursive: true, force: true});
  }
}, 30000);

test('a loaded pure source updates in the same turn and rolls back with its key', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-pure-'));
  let browser;
  try {
    mkdirSync(join(app, 'modules/web'), { recursive: true });
    writeFileSync(join(app, 'modules/web/index.mjs'), `export function implementation() {
      window.calls = [];
      return {
        compute: Object.assign(id => {
          if (id === 2) return 42;
          if (id === 3) return Promise.resolve('late');
          return 'result ' + id;
        }, { pure: true }),
        request: Object.assign(id => { window.calls.push(id); return id; }, { pure: 'true' })
      };
    }`);
    writeFileSync(join(app, 'app.json'), JSON.stringify({ app: { id: 'dev.example.pure', name: 'Pure' }, modules: ['app-sources'] }));
    writeFileSync(join(app, 'app.contract'), `component App:
  state revision = 0
  resource answer = compute(revision) as shape string
  resource count = request(revision) as shape number
  action step:
    revision = revision + 1
  action refuse:
    revision = -1
  view:
    column:
      text (current(answer) ? answer : failed(answer) ? "failed" : "waiting") testId="value"
      text count width=(100 / (answer == "result -1" ? 0 : 1))
      button "Next" press=step
      button "Refuse" press=refuse
`);
    browser = await suiteBrowser();
    const page = await publishedPage(app, join(app, 'site'), browser);
    await page.getByText('result 0', { exact: true }).waitFor();
    const turn = (name = 'Next') => page.getByRole('button', { name }).evaluate(button => {
      button.click();
      return document.querySelector('[data-testid="value"]').textContent;
    });
    expect(await turn()).toBe('result 1');
    expect(await turn('Refuse')).toBe('result 1');
    expect(await turn()).toBe('failed');
    expect(await turn()).toBe('failed');
    expect(await turn()).toBe('result 4');
    expect(await page.evaluate(() => window.calls)).toEqual([0, 1, 2, 3, 4]);
  } finally {
    await browser?.close();
    rmSync(app, { recursive: true, force: true });
  }
});

test('pure app methods return synchronously for ordinary reads, pages and mutations', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-pure-dispatch-'));
  let browser;
  try {
    mkdirSync(join(app, 'modules/web'), {recursive: true});
    writeFileSync(join(app, 'app.json'), JSON.stringify({app:{id:'dev.example.reads',name:'Reads'}, modules:['app-sources']}));
    writeFileSync(join(app, 'modules/web/index.mjs'), `export function implementation() {
      const method = value => Object.assign(sync => sync ? value : Promise.resolve(value), {pure:true});
      return { read:method('ok'), batch:method({token:null}), store:method('ok') };
    }`);
    writeFileSync(join(app, 'app.contract'), `type Page = { token: string? }
component App:
  state sync = false
  resource greeting = read(sync) as shape string
  resource feed = batch(sync, cursor)
    pages cursor: string
    next page => page.token
    limit 3
    as shape Page
  mutation saved as shape string
  action storeValue:
    send saved = store(sync)
  action retry:
    sync = true
  view:
    column:
      text (match failure(greeting) { case some(why) => why.message, case none => greeting })
      text (match failure(feed) { case some(why) => why.message, case none => feed.length.toString() })
      text (match failure(saved) { case some(why) => why.message, case none => "" })
      text (match saved { case some(value) => "saved " + value, case none => "" })
      button "Store" press=storeValue
      button "Retry" press=retry
`);
    browser = await suiteBrowser();
    const page = await publishedPage(app, join(app, 'site'), browser);
    const show = text => page.getByText(text, {exact:true}).waitFor();
    const store = () => page.getByRole('button', {name:'Store'}).click();
    const refused = name => show(name + ': A pure source must return a synchronous value');
    await refused('read');
    await store();
    await refused('batch');
    await refused('store');
    await page.getByRole('button', {name:'Retry'}).click();
    await show('ok');
    await show('1');
    await store();
    await show('saved ok');
  } finally {
    await browser?.close();
    rmSync(app, {recursive:true, force:true});
  }
}, 30000);

test('the visible row survives scrolling past virtual list padding', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-list-padding-'));
  let browser;
  try {
    copyFileSync('apps/hello/app.json', join(app, 'app.json'));
    const names = Array.from({length: 60}, (_, i) => String(i));
    writeFileSync(join(app, 'app.contract'), `component App:
  state names = ${JSON.stringify(names)}
  view:
    column:
      list virtualized=true height=100 padding-top=80 estimated-item-height=20:
        for name in names key=name:
          column height=20:
            text name
`);
    browser = await suiteBrowser();
    const page = await publishedPage(app, join(app, 'site'), browser);
    const rail = page.locator('[data-k=window-rail]');
    for (const index of [0, 30, 0]) {
      await rail.evaluate(async (el, i) => {
        el.parentElement.scrollTop = 80 + i * 20;
        await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      }, index);
      await page.waitForFunction(i => {
        const rail = document.querySelector('[data-k=window-rail]');
        const {top, left} = rail.parentElement.getBoundingClientRect();
        return document.elementFromPoint(left + 10, top + 10)?.closest('[role=listitem]')?.textContent === String(i);
      }, index);
    }
  } finally {
    await browser?.close();
    rmSync(app, {recursive: true, force: true});
  }
}, 30000);

test('named sources keep bytes and concurrent queue appends through a reload', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-offline-'));
  const site = join(app, 'site');
  let browser;
  try {
    writeFileSync(join(app, 'app.json'), JSON.stringify({
      app: { id: 'org.exact.fixture.files', name: 'Notes' },
      modules: ['app-sources'],
    }));
    writeFileSync(join(app, 'app.contract'), `component App:
  resource answer = offline() as shape string
  view:
    text answer testId="answer"
`);
    writeFileSync(join(app, 'app.ts'), "export { offline } from './offline.ts'");
    writeFileSync(join(app, 'offline.ts'), `
export async function offline() {
  const { fs } = import.meta.storage
  const { data, cache } = fs.directories
  const image = cache + '/attachment'
  const queue = data + '/queue'
  const first = !(await fs.readdir(cache)).includes('attachment')
  if (first) {
    const bytes = new Uint8Array(80002)
    bytes[1] = 11
    const writing = fs.atomicWriteFile(image, bytes.subarray(1, 80001))
    bytes[1] = 77
    await writing
    await fs.writeFile(queue, new Uint8Array([1]))
    await Promise.all([2, 3].map(n => fs.appendFile(queue, new Uint8Array([n]))))
  }
  const saved = new Uint8Array(await fs.readFile(image))
  const jobs = new Uint8Array(await fs.readFile(queue))
  try {
    await fs.writeFile(data + '/../outside', jobs)
    return 'bad path accepted'
  } catch {}
  if (!first) {
    await fs.rm(image)
    if ((await fs.readdir(cache)).length !== 0) return 'delete failed'
  }
  return [first, saved.length, saved[0], jobs.sort().join('')].join(':')
}`);
    browser = await suiteBrowser();
    const page = await publishedPage(app, site, browser);
    await page.getByTestId('answer').filter({ hasText: /^true:80000:11:123$/ }).waitFor();
    await page.reload();
    await page.getByTestId('answer').filter({ hasText: /^false:80000:11:123$/ }).waitFor();
    // Reuse the same browser origin and tab with a different app identity.
    writeFileSync(join(app, 'app.json'), JSON.stringify({
      app: { id: 'org.exact.fixture.other', name: 'Other' },
      modules: ['app-sources'],
    }));
    writeFileSync(join(app, 'offline.ts'), `
export async function offline() {
  const { fs } = import.meta.storage
  return (await fs.readdir(fs.directories.data)).length ? 'wrong app' : 'empty'
}`);
    rmSync(site, { recursive: true });
    const build = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app, '--out', site]);
    expect(build.exitCode, build.stdout.toString() + build.stderr.toString()).toBe(0);
    await page.reload();
    await page.getByTestId('answer').filter({ hasText: /^empty$/ }).waitFor();
  } finally {
    await browser?.close();
    rmSync(app, { recursive: true, force: true });
  }
}, 30000);

test('a pull at the scroll origin refreshes once and waits for the app to finish', async () => {
  const app = mkdtempSync(join(tmpdir(), 'exact-refresh-'));
  let browser;
  try {
    copyFileSync('apps/hello/app.json', join(app, 'app.json'));
    writeFileSync(join(app, 'app.contract'), `component App:
  state busy = false
  state count = 0
  action reload:
    count = count + 1
    busy = true
  action done:
    busy = false
  view:
    column:
      scroll refresh=reload refreshing=busy height=200:
        text \`Refresh \${count}\` height=500
      button "Done" press=done
`);
    browser = await suiteBrowser();
    const page = await publishedPage(app, join(app, 'site'), browser);
    const list = page.locator('[data-exact-refreshing]');
    const pull = (dy, options = {}) => list.evaluate((el, {dy, dx = 0, y = 0, cancel = false}) => {
      el.scrollTop = y;
      if (el.scrollTop !== y) throw Error('fixture does not scroll');
      const target = el.firstElementChild;
      function send(name, x, y) {
        const touch = new Touch({identifier: 2, target, clientX: x, clientY: y});
        const touches = name === 'touchstart' || name === 'touchmove' ? [touch] : [];
        target.dispatchEvent(new TouchEvent(name, {bubbles: true, cancelable: true, touches, changedTouches: [touch]}));
      }
      send('touchstart', 20, 20);
      send('touchmove', 20 + dx, 20 + dy);
      send(cancel ? 'touchcancel' : 'touchend', 20 + dx, 20 + dy);
    }, {dy, ...options});
    await pull(100, {y: 50});
    await pull(100, {dx: 140});
    await pull(20);
    await pull(100, {cancel: true});
    expect(await list.textContent()).toBe('Refresh 0');
    await pull(100);
    await pull(100);
    expect(await list.textContent()).toBe('Refresh 1');
    expect(await list.getAttribute('data-exact-refreshing')).toBe('true');
    await page.getByText('Done').click();
    await pull(100);
    expect(await list.textContent()).toBe('Refresh 2');
  } finally {
    await browser?.close();
    rmSync(app, {recursive: true, force: true});
  }
}, 30000);
