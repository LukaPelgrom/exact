import { afterAll, beforeAll, expect, test } from 'bun:test';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { staticPublication } from '../serve/static-publication.mjs';
import { webContentType } from '../serve/serve.mjs';
import { webPublisher } from './support/browser.mjs';

const fixture = join(import.meta.dir, '../../apps/web-fixture/texts');
const cli = webPublisher(process.env.EXACT_WEB_PUBLISHER);
let browser, work;

beforeAll(async () => {
  browser = await suiteBrowser();
  work = mkdtempSync(join(tmpdir(), 'exact-texts-'));
});
afterAll(async () => {
  await browser?.close();
  if (work) rmSync(work, { recursive: true, force: true });
});

function publish(app, name, flags = []) {
  const out = join(work, name);
  const build = Bun.spawnSync([cli, '--static-web', 'build', app, '--out', out, '--json', ...flags]);
  expect(build.exitCode, build.stdout.toString() + build.stderr.toString()).toBe(0);
  writeFileSync(out + '.json', build.stdout);
  const serve = staticPublication(out);
  return Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    const { found, status } = await serve(new URL(request.url).pathname);
    if (!found) return new Response(null, { status });
    const headers = { 'content-type': webContentType(found.route) };
    if (found.policy) headers['content-security-policy'] = found.policy;
    return new Response(found.body, { status, headers });
  } });
}

const texts = page => page.locator('[data-testid]').allTextContents();

test('only the selected table loads and both labels survive a press', async () => {
  const server = publish(fixture, 'site');
  try {
    for (const [locale, noun, button, table] of [
      ['en-US', 'items', 'Add'],
      ['de-DE', 'Dinge', 'Mehr', 'de'],
      ['de-AT', 'Sachen', 'Add', 'de-AT'],
    ]) {
      const page = await browser.newPage({ locale });
      const requests = [];
      page.on('request', request => {
        if (request.resourceType() === 'fetch') requests.push(new URL(request.url()).pathname);
      });
      try {
        await page.goto(server.url.href);
        await page.getByText('1 ' + noun, { exact: true }).waitFor();
        expect(await texts(page), locale).toEqual(['1 ' + noun, button]);
        await page.getByTestId('run').click();
        expect(await texts(page), locale).toEqual(['2 ' + noun, button]);
        expect(requests, locale).toEqual(table ? ['/exact-texts/' + table + '.json'] : []);
      } finally {
        await page.context().close();
      }
    }
  } finally {
    server.stop(true);
  }
}, 60000);

test('a pending translation leaves the clock and text in the same locale', async () => {
  const app = join(work, 'clock');
  cpSync(fixture, app, { recursive: true });
  writeFileSync(join(app, 'app.contract'), `component App:
  resource clock = exactTime()
  view:
    column:
      text clock.resolvedLocale testId="locale"
      text t("count", n="2") testId="count"
      text t("__proto__") testId="base"
      text t("constructor") testId="fallback"
`);
  const en = join(app, 'strings/en.json');
  writeFileSync(en, JSON.stringify({
    ...JSON.parse(readFileSync(en)),
    ['__proto__']: 'Label </script>',
    constructor: 'Build',
    count: '{ $n } items \\{n\\}',
  }));
  const server = publish(app, 'clock-site', ['--dev']);
  const page = await browser.newPage({ locale: 'de-DE' });
  const pending = Promise.withResolvers();
  const requests = [];
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.route('**/exact-texts/*', async route => {
    const path = new URL(route.request().url()).pathname;
    requests.push(path);
    if (path.endsWith('/de.json')) await pending.promise;
    await route.continue();
  });
  const change = tag => page.evaluate(language => {
    Object.defineProperty(navigator, 'language', { value: language, configurable: true });
    dispatchEvent(new Event('languagechange'));
  }, tag);
  const shown = async (locale, count) => {
    await page.getByText(locale, { exact: true }).waitFor();
    expect(await texts(page)).toEqual([locale, count, 'Label </script>', 'Build']);
  };
  try {
    const started = page.waitForRequest('**/exact-texts/de.json');
    await page.goto(server.url.href);
    await started;
    await shown('en', '2 items {n}');
    await change('de-CH');
    await change('de-AT');
    await shown('de-AT', '2 Sachen');
    pending.resolve();
    await change('DE-de');
    await shown('de', '2 Dinge');
    await change('fr');
    await shown('en', '2 items {n}');
    await change('de-AT');
    await shown('de-AT', '2 Sachen');
    expect(requests).toEqual(['/exact-texts/de.json', '/exact-texts/de-AT.json']);
    expect(errors).toEqual([]);
  } finally {
    pending.resolve();
    await page.context().close();
    server.stop(true);
  }
}, 60000);

test('a literal route activates only when it reads the locale', async () => {
  const app = join(work, 'routes');
  cpSync(fixture, app, { recursive: true });
  writeFileSync(join(app, 'app.contract'), `routes nav:
  home "/" render=build
  about "/about" render=build

component App:
  view:
    column:
      if top(nav).name == "about":
        text t("add")
      else:
        link href=path("about"):
          text "About"
`);
  const server = publish(app, 'routed');
  const page = await browser.newPage({ locale: 'de-DE' });
  try {
    await page.goto(server.url.href);
    expect(await page.locator('script').count()).toBe(0);
    const { result } = JSON.parse(readFileSync(join(work, 'routed.json')));
    expect(result.static_route_reasons['about/index.html'].slot).toBe('#locale');
    await page.getByText('About').click();
    await page.getByText('Mehr').waitFor();
  } finally {
    await page.context().close();
    server.stop(true);
  }
}, 60000);
