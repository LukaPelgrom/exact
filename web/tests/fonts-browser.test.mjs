import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';

const root = resolve(import.meta.dir, '../..');
const cli = process.env.EXACT_FONTS_CLI ?? tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
const ttf = join(root, 'web/tests/fixtures/InterVariable.ttf');

let browser, work;
beforeAll(async () => {
  browser = await suiteBrowser('chromium');
  work = mkdtempSync(join(tmpdir(), 'exact-fonts-'));
});
afterAll(async () => {
  await browser?.close();
  if (work) rmSync(work, { recursive: true, force: true });
});

// Chrome decodes the WOFF2 file the build encodes from a TTF face. The text it
// draws must match the same face loaded from the TTF, pixel for pixel, at two
// weights of its `wght` axis, and differ from the fallback.
test('a TTF face is served as WOFF2 and Chrome draws it as the TTF', async () => {
  const app = join(work, 'app'), out = join(app, 'out');
  mkdirSync(join(app, 'assets'), { recursive: true });
  writeFileSync(join(app, 'app.json'), '{"name":"Fonts","app":{"id":"dev.exact.fonts","name":"Fonts"}}');
  writeFileSync(join(app, 'assets/Book.ttf'), readFileSync(ttf));
  writeFileSync(join(app, 'app.contract'), 'font "Book" = "assets/Book.ttf"\ncomponent App:\n  view:\n    text "Chapter one" font-family="Book, monospace" testId="sample"\n');
  const result = Bun.spawnSync([cli, '--static-web', 'build', app, '--out', out, '--json'], { cwd: root });
  expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
  const html = readFileSync(join(out, 'index.html'), 'utf8');
  const src = /@font-face\{font-family:"Book";src:url\("(\/assets\/Book\.[0-9a-f]{12}\.woff2)"\) format\("woff2"\)/.exec(html);
  expect(src, html).not.toBeNull();
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: request => {
    const path = new URL(request.url).pathname;
    if (path === '/source.ttf') return new Response(Bun.file(ttf));
    return path === '/' ? new Response(html, { headers: { 'content-type': 'text/html' } }) : new Response(Bun.file(join(out, path)));
  } });
  let page;
  try {
    page = await browser.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(server.url.href);
    const reading = await page.evaluate(async () => {
      await document.fonts.ready;
      const published = [...document.fonts].find(face => face.family === 'Book');
      const source = new FontFace('Source', 'url(/source.ttf)', { weight: '100 900' });
      document.fonts.add(await source.load());
      const draw = (family, weight) => {
        const canvas = document.createElement('canvas');
        canvas.width = 600; canvas.height = 80;
        const context = canvas.getContext('2d');
        context.font = `${weight} 40px ${family}`;
        context.fillText('Hamburgefonts 0123', 4, 56);
        return { width: context.measureText('Hamburgefonts 0123').width, pixels: Array.from(context.getImageData(0, 0, 600, 80).data) };
      };
      const same = weight => {
        const [a, b] = [draw('Book', weight), draw('Source', weight)];
        return a.width === b.width && a.pixels.every((value, i) => value === b.pixels[i]) && a.pixels.some(value => value !== 0);
      };
      return {
        status: published?.status,
        sample: document.querySelector('[data-testid=sample]').getBoundingClientRect().width,
        fallback: draw('monospace', 400).width,
        book: draw('Book', 400).width,
        same: [same(400), same(800)],
      };
    });
    expect(reading.status).toBe('loaded');
    expect(reading.book).not.toBe(reading.fallback);
    expect(reading.same).toEqual([true, true]);
    expect(errors).toEqual([]);
    console.info(JSON.stringify({ src: src[1], ...reading }));
  } finally {
    server.stop(true);
    await page?.context().close();
  }
}, 30000);
