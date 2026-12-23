import { expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { once, rejectionMessage } from './differential.mjs';

const host = 'https://images.example/';
const pixel = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
// A 400px port over 200px rows shows two. The images of the next 2,500px reach row 14.
// The index makes every update wrap its items again. Row 40 names no allowed URL.
const source = (height, index) => `component App
  state marks = 0
  action mark
    marks = marks + 1
  view
    column
      button press=mark testId="mark"
        text \`\${marks}\`
      list listStyle="none" virtualized=true estimated-item-height=${height} height=400 overflow-y="auto" testId="list"
        for row${index} in [${Array.from({ length: 60 }, (_, i) => `"${i === 40 ? 'javascript:' : host}${i}"`)}] key=row
          column height=${height}
            image \`\${row}.png\` width=10 height=10 alt="" testId=\`image-\${row}\`
            text \`\${${index ? 'i' : 'row'}}:\${marks}\`
      list listStyle="none" virtualized=true estimated-item-height=200 height=400 overflow-y="auto"
        for n in range(60) key=n
          column height=200
            text \`\${n}:\${marks}\`
`;

async function ahead(browser, html, { quiet, last = 14 } = {}) {
  const page = await browser.newPage({ viewport: { width: 420, height: 600 } });
  const asked = [], errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.addInitScript(() => {
      const Native = Image;
      window.built = 0;
      window.Image = function() { window.built++; return new Native(); };
    });
    if (quiet === 'data saving on') await page.addInitScript(() =>
      Object.defineProperty(navigator, 'connection', { value: { saveData: true } }));
    if (quiet === 'the page hidden') await page.addInitScript(() =>
      Object.defineProperty(document, 'hidden', { value: true }));
    await page.route('**/*', route => {
      const url = route.request().url();
      if (!url.startsWith(host)) return route.fulfill({ contentType: 'text/html', body: html });
      asked.push(parseInt(url.slice(host.length)));
      return route.fulfill({ contentType: 'image/png', body: pixel, headers: { 'Cache-Control': 'max-age=600' } });
    });
    await page.goto('https://window.example/');
    const settle = () => page.evaluate(() => new Promise(done => {
      requestAnimationFrame(() => requestAnimationFrame(() =>
        (globalThis.requestIdleCallback ?? setTimeout)(() => setTimeout(done, 50))));
    }));
    await page.getByTestId(`image-${host}0`).waitFor();
    await settle();
    const mounted = await page.locator('img').count();
    const first = [...asked].sort((a, b) => a - b);
    if (quiet) {
      expect(first.length, `images fetched with ${quiet}`).toBeLessThanOrEqual(mounted);
      return;
    }
    expect(first, `images fetched once each, to row ${last}`)
      .toEqual(Array.from({ length: last + 1 }, (_, i) => i).filter(i => i !== 40));
    if (last !== 14) return;
    expect(mounted, 'rows mounted').toBeLessThan(6);
    const built = await page.evaluate(() => window.built);
    await page.getByTestId('mark').click();
    await settle();
    expect(await page.evaluate(() => window.built), 'images built after an update that rebuilds the rows').toBe(built);
    await page.getByTestId('list').evaluate(list => { list.scrollTop = 1200; });
    await page.getByTestId(`image-${host}7`).waitFor();
    await settle();
    expect(asked.filter(row => row < 15).length, 'requests for the rows scrolled in').toBe(15);
    expect(Math.max(...asked), 'images fetched after the scroll').toBe(20);
    expect(errors).toEqual([]);
  } finally {
    await page.close();
  }
}

async function rowsMounted(browser, html) {
  const page = await browser.newPage({ viewport: { width: 420, height: 600 } });
  try {
    await page.route('**/*', route => route.fulfill({ contentType: 'text/html', body: route.request().url().startsWith(host) ? '' : html }));
    await page.goto('https://window.example/');
    await page.getByTestId(`image-${host}0`).waitFor({ state: 'attached' });
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
    return await page.locator('img').count();
  } finally {
    await page.close();
  }
}

export function registerListImages({ cli, engine }) {
  test('an idle list fetches the images of the rows a scroll reaches next', async () => {
    const work = mkdtempSync(join(tmpdir(), 'list-images-'));
    const browser = await suiteBrowser(engine);
    try {
      const app = join(work, 'app');
      mkdirSync(app);
      writeFileSync(join(app, 'app.json'), JSON.stringify({ name: 'Images', app: { id: 'test.images', name: 'Images' } }));
      const build = async (mode, height = 200, index = '') => {
        const out = mkdtempSync(join(work, 'out-')) + '/site';
        writeFileSync(join(app, 'app.contract'), source(height, index));
        const args = [cli, '--static-web', 'build', app, '--out', out, '--json'];
        if (mode === 'development') args.push('--dev');
        const result = Bun.spawnSync(args);
        expect(result.exitCode, String(result.stdout) + String(result.stderr)).toBe(0);
        return await Bun.file(join(out, 'index.html')).text();
      };
      const quiet = ['data saving on', 'the page hidden'];
      let page;
      for (const mode of ['release', 'development']) {
        await ahead(browser, await build(mode));
        await ahead(browser, page = await build(mode, 200, ', i'));
        for (const state of quiet) await ahead(browser, page, { quiet: state });
      }
      // Short rows reach the limit of one pass before the distance.
      const dense = await build('development', 20);
      const last = await rowsMounted(browser, dense) + 23;
      await ahead(browser, dense, { last });
      const seeds = [
        ['+2500', '+200', {}, 'to row 14'],
        ['old&&windowSameItem(old.item,item)?old:', '', {}, 'images built after an update that rebuilds the rows'],
        ['windowSameItem(old.item,item)', 'old.item===item', {}, 'images built after an update that rebuilds the rows'],
        ['||navigator.connection?.saveData', '', { quiet: quiet[0] }, 'with data saving on'],
        ['||document.hidden', '', { quiet: quiet[1] }, 'with the page hidden'],
      ];
      for (const [text, replacement, options, refusal] of seeds)
        expect(await rejectionMessage(ahead(browser, once(page, text, replacement), options))).toMatch(refusal);
      expect(await rejectionMessage(ahead(browser, once(dense, 'end+24', 'end+99'), { last })))
        .toMatch(`to row ${last}`);
    } finally {
      await browser.close();
      rmSync(work, { recursive: true, force: true });
    }
  });
}
