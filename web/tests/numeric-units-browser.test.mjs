import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';

const root = resolve(import.meta.dir, '../..');
const cli = process.env.EXACT_LIST_MAXIMUM_CLI ?? tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
const units = ['px', '%', 'em', 'rem', 'vw', 'vh', 'vmin', 'vmax', 'svw', 'svh', 'lvw', 'lvh', 'dvw', 'dvh'];

let browser, work;
beforeAll(async () => {
  browser = await suiteBrowser('chromium');
  work = mkdtempSync(join(tmpdir(), 'exact-numeric-units-'));
});
afterAll(async () => {
  await browser?.close();
  if (work) rmSync(work, { recursive: true, force: true });
});

function source() {
  const boxes = units.map((unit, i) => `      view width=\`\${size}${unit}\` height=4 font-size=8 testId="slot-${i}"\n` +
    `      view width=(size == 25 ? "25${unit}" : "10${unit}") height=4 font-size=8 testId="literal-${i}"`).join('\n');
  return `component App:
  state size = 10
  action grow:
    size = 25
  action invalid:
    size = -1
  action overflow:
    size = size / 0
  view:
    column width=400:
      button "Grow" press=grow
      button "Invalid" press=invalid
      button "Overflow" press=overflow
${boxes}
`;
}

async function visit(name, sourceCode, dev, check) {
  const app = join(work, `${name}-${dev}`), out = join(app, 'out');
  mkdirSync(app);
  writeFileSync(join(app, 'app.json'), '{"name":"Units","app":{"id":"dev.exact.units","name":"Units"}}');
  writeFileSync(join(app, 'app.contract'), sourceCode);
  const result = Bun.spawnSync([cli, '--static-web', 'build', app, '--out', out, '--json', ...(dev ? ['--dev'] : [])], { cwd: root });
  expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
  const html = readFileSync(join(out, 'index.html'), 'utf8');
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response(html, { headers: { 'content-type': 'text/html' } }) });
  let page;
  try {
    page = await browser.newPage({ viewport: { width: 800, height: 600 } });
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(server.url.href);
    await check(page);
    expect(errors).toEqual([]);
  } finally {
    server.stop(true);
    await page?.context().close();
  }
}

for (const dev of [false, true]) {
  test(`a numeric slot in each length unit matches its literal in Chrome (dev=${dev})`, async () => {
    await visit('units', source(), dev, async page => {
      const widths = kind => page.locator(`[data-testid^="${kind}-"]`).evaluateAll(nodes => nodes.map(n => n.getBoundingClientRect().width));
      const initial = await widths('literal');
      expect(initial).toHaveLength(units.length);
      expect(await widths('slot')).toEqual(initial);
      await page.getByText('Grow').click();
      const grown = await widths('literal');
      expect(grown).toHaveLength(units.length);
      expect(grown.every((width, i) => width > initial[i])).toBe(true);
      expect(await widths('slot')).toEqual(grown);
      for (const action of ['Invalid', 'Overflow']) {
        await page.getByText(action).click();
        expect(await widths('slot'), action).toEqual(grown);
      }
      console.info(JSON.stringify({ dev, units, initial, grown }));
    });
  });

  test(`numeric styles bind line height, aspect ratio, transform origin and SVG geometry (dev=${dev})`, async () => {
    const rows = readFileSync(join(import.meta.dir, 'numeric-rows.contract.in'), 'utf8');
    await visit('rows', rows, dev, async page => {
      const check = async n => {
        const actual = await page.evaluate(() => {
          const node = id => document.querySelector('[data-testid=' + id + ']');
          const css = id => getComputedStyle(node(id));
          return {
            lines: [css('unitless').lineHeight, css('pixels').lineHeight],
            heights: ['single', 'mixed', 'ratio'].map(id => node(id).getBoundingClientRect().height),
            origins: ['mixed', 'origin'].map(id => css(id).transformOrigin),
            circle: ['cx', 'cy', 'r'].map(p => css('circle')[p]),
            rect: ['x', 'y', 'rx', 'ry'].map(p => css('rect')[p]),
          };
        });
        const px = v => v + 'px';
        expect(actual).toEqual({
          lines: [px(n * 10), px(n)],
          heights: [60 / n, 60 / n, 60 * (n + 1) / n],
          origins: [px(n) + ' 1px', px(-n) + ' ' + px(n)],
          circle: [-n, 1 - n, n].map(px),
          rect: [-n, 1 - n, n, n + 1].map(px),
        });
      };
      const press = name => page.getByRole('button', { name, exact: true }).click();
      await check(2);
      await press('More');
      await check(3);
      for (const name of ['Overflow', 'Line', 'Pixels', 'Width', 'Height', 'Radius', 'Horizontal', 'Vertical']) {
        await press(name);
        await check(3);
      }
      await press('More');
      await check(4);
      const inverse = page.getByTestId('inverse');
      const height = () => inverse.evaluate(node => node.getBoundingClientRect().height);
      expect(await height()).toBe(48);
      await press('Zero');
      expect(await height()).toBe(0);
    });
  });
}
