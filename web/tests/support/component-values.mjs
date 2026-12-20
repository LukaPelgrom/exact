import { expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { decodePng } from '../../../tools/browser/png.mjs';

export async function componentPercent(publish, visit) {
  const html = publish('component-percent', `fn pct(n: number) -> string = \`\${round(n)}%\`
component App:
  state n = 25
  action grow:
    n = 75
  view:
    column padding-left=min(n, 50) margin-left=(n > 25 ? -n : 0) testId="holder":
      Bar(value=n)
      Bar(value=50)
      row display="grid" grid-template-columns=\`[first] minmax(0, \${n}px) 1fr\`
        backgroundMaterial=(n == 25 ? "sidebar" : "glass") background-color="#123456"
        width=\`min(max(\${n}px, 16px), calc(100vw - 20px))\`
        column-gap=(n / 25)
        testId="tracks"
        box width=4 height=4 rotate=(n * 2) order=(-n) border-radius=(n / 25)
          border-width="-exact-hairline"
          border-style="solid"
          testId="mark"
        box width=\`calc(150% / \${n})\` testId="part"
      button "Grow" press=grow
component Bar:
  props:
    value: number
  view:
    column width=200:
      column width=pct(value) height=10 opacity=(value / 100) background-color="red" testId="bar"
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    const widths = () => page.getByTestId('bar').evaluateAll(nodes => nodes.map(n => n.getBoundingClientRect().width));
    expect(await widths()).toEqual([50, 100]);
    expect(await page.getByTestId('tracks').evaluate(el => getComputedStyle(el).backgroundColor)).toBe('rgb(18, 52, 86)');
    await page.getByRole('button', {name: 'Grow'}).click();
    expect(await widths()).toEqual([150, 100]);
    expect(await page.getByTestId('holder').evaluate(el => [el.style.paddingLeft, el.style.marginLeft]))
      .toEqual(['50px', '-75px']);
    expect(await page.getByTestId('tracks').evaluate(el => [el.offsetWidth, el.style.columnGap, el.style.gridTemplateColumns]))
      .toEqual([75, '3px', '[first] minmax(0px, 75px) 1fr']);
    expect(await page.getByTestId('mark').evaluate(el => [el.style.rotate, el.style.order, el.style.borderTopLeftRadius, getComputedStyle(el).borderTopWidth]))
      .toEqual(['150deg', '-75', '3px', '1px']);
    expect(await page.getByTestId('part').evaluate(el => el.style.width)).toBe('2%');
    expect(await page.getByTestId('bar').evaluateAll(nodes => nodes.map(n => n.style.opacity))).toEqual(['0.75', '0.5']);
  });
}

export async function functionIcons(build, visit) {
  const {result, out} = build('function-icons', `fn choose(n: number) -> string = n == 25 ? "symbol:icon.sunrise" : "symbol:icon.moon"
type Viewport = { width: number, prefersReducedMotion: bool }
component App:
  resource viewport = exactViewport() as shape Viewport
  state n = 25
  state tint = "#123456"
  state name = "moon"
  action reject:
    name = "missing"
  action edit(value: string):
    tint = value
  action grow:
    n = 75
  view:
    column width=viewport.width:
      image (n == 25 ? "symbol:icon.mark" : "symbol:icon.moon") width=24 height=24 color=tint alt="Mark"
      image choose(n) width=100 height=30 color=tint testId="bar"
      image (n == 25 ? "/preview.png" : "symbol:icon." + name) alt="Preview" testId="preview"
      image ("symbol:" + (n == 25 ? "close" : "xmark")) testId="alias"
      button "Unknown icon" press=reject
      input aria-label="Tint" value=tint input=edit
      text \`\${n}\` translate=(n == 25 ? "-50%" : "2px -50%") testId="label"
      button "Grow" press=grow
`, false, {
  "app.forma": `forma chart
icons
  icon.mark = icon(svg "icons/mark.svg")
  icon.sunrise = icon(sf "sunrise.fill", svg "icons/sun-horizon.svg")
  icon.moon = icon(sf "moon.stars.fill", svg "icons/moon.svg")
`,
  "assets/icons/mark.svg": '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -24 24 24"><path fill="none" stroke="#333333" stroke-width="2" d="M2 -22L22 -2H2Z"/></svg>',
  "assets/icons/sun-horizon.svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path d=\"M2 2H22V22H2Z\"/></svg>\n",
  "assets/icons/moon.svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path d=\"M12 2L22 22H2Z\"/></svg>\n"
  });
  expect(result.exitCode, result.stdout.toString()).toBe(0);
  await visit(readFileSync(join(out, 'index.html'), 'utf8'), async (page, url) => {
    await page.goto(url.href);
    const mark = page.getByRole('img', {name:'Mark'});
    const {data, width} = decodePng(await mark.screenshot());
    const pixel = (x, y) => {
      const i = 4 * (y * width + x);
      return Array.from(data.subarray(i, i + 3));
    };
    expect(pixel(2, 12)).toEqual([18, 52, 86]);
    expect(pixel(6, 12)).toEqual([255, 255, 255]);
    const path = page.getByTestId('bar').locator('path');
    expect(await path.getAttribute('d')).toBe('M2 2H22V22H2Z');
    const alias = page.getByTestId('alias').locator('path');
    const close = await alias.getAttribute('d');
    const preview = page.getByRole('img', {name:'Preview'});
    expect(await preview.getAttribute('src')).toBe('/preview.png');
    const shift = () => page.getByTestId('label').evaluate(el => getComputedStyle(el).translate);
    expect(await shift()).toBe('-50%');
    await page.getByRole('button', {name: 'Grow'}).click();
    expect(await mark.locator('path').getAttribute('d')).toBe('M12 2L22 22H2Z');
    expect(await mark.evaluate(el => getComputedStyle(el).maskImage)).toBe('none');
    expect(await path.getAttribute('d')).toBe('M12 2L22 22H2Z');
    expect(await preview.locator('path').getAttribute('d')).toBe('M12 2L22 22H2Z');
    expect(await alias.getAttribute('d')).toBe(close);
    await page.getByRole('button', {name:'Unknown icon'}).click();
    expect(await preview.locator('path').getAttribute('d')).toBe('M12 2L22 22H2Z');
    expect(await shift()).toBe('2px -50%');
    const color = () => path.evaluate(el => getComputedStyle(el).color);
    expect(await color()).toBe('rgb(18, 52, 86)');
    await page.getByRole('textbox').fill('#abcDEF');
    expect(await color()).toBe('rgb(171, 205, 239)');
    await page.getByRole('textbox').fill('#000000;display:none');
    expect(await color()).toBe('rgb(171, 205, 239)');
  }, path => {
    if (/^\/assets\/icons\/mark\.[a-f0-9]{12}\.svg$/.test(path)) {
      return new Response(readFileSync(join(out, path)), {headers:{'content-type':'image/svg+xml'}});
    }
  });
}
