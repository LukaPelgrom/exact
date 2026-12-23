import { expect } from 'bun:test';
import { once } from './differential.mjs';

// Rows near the scroll target take 96 px. Some image cases collapse row 1.
const id = 'id=`row-${position - prepended}` testId=`row-${position - prepended}`';
const text = '\n                text `Row ${position - prepended}`\n';
const roots = new Map([
  ['-link-root', ['link href="/detail" height=96 ' + id + ':' + text, '']],
  ['-image-root', ['image "/row.svg" alt=`Row ${position - prepended}` width=60 height=96 ' + id + '\n', '']],
  ['-late-image-root', ['image `/row.svg?row=${position - prepended}` alt="" width=60 ' + id + '\n', '']],
  ['-failed-image-root', ['image `/row.svg?row=${position}&retry=${position < 78 ? picked : -1}` alt="" width=60 ' + id + '\n', '']],
  ['-clipped-image-root', ['row height=(position - prepended == 1 ? 0 : 96) overflow="hidden" ' + id + ':\n' +
    '                image `/row.svg?row=${position - prepended}` alt="" width=60 height=96\n', '']],
  ['-hidden-image-root', ['row height=(position - prepended == 1 ? "auto" : "96px") ' + id + ':\n' +
    '                image `/row.svg?row=${position - prepended}` alt="" loading="lazy" display=(position - prepended == 1 ? "none" : "block")\n', '']],
  ['-button-root', ['button press=pick(position) height=96 ' + id + ':' + text, '']],
  ['-margin-root-baked', ['row height=80 margin-top=8 margin-bottom=8 ' + id + ':' + text, ' border-width=1 border-style="solid"']],
  // Each margin is 2vh in the browser and resolves to zero at build time.
  ['-viewport-margin-root-baked', ['view height=76.8 font-size="2vh" margin-block="1em" ' + id + ':' + text, '']],
  ['-child-margin-root-baked', ['link href="/detail" aria-label="Open" ' + id + ':\n' +
    '                view height=80 margin-block=8\n', '']],
  ['-markdown-root', ['text "[Open](/detail)" markup="markdown" user-select="none" min-height=96 ' + id + '\n', '']],
  ['-shared-root', ['row min-height=96 ' + id + ':\n                Card(n=position, pick=pick)\n', '']],
  ['-limit-root', ['row min-height=96 ' + id + ':' + text, '']],
]);
export const rootSelections = [...roots.keys(), '-sized-images'];
const reportKey = new Set(['-link-root', '-button-root', '-image-root']);

export function rootSource(source, selection) {
  if (selection === '-sized-images') {
    const list = source.slice(source.indexOf('          list virtualized'), source.indexOf('row height=96 gap=8'));
    return source.slice(0, source.indexOf(list)) + list +
      'row min-height=96:\n                image `/row.svg?row=${position}` alt="" width=60 height=48 loading="eager"\n' +
      list.replace('testId="list"', 'testId="second"') + 'row min-height=96:\n                text position.toString()\n';
  }
  if (!roots.has(selection)) return source;
  const [row, list] = roots.get(selection);
  source = once(source, source.slice(source.indexOf('row height=96 gap=8')), row);
  if (selection === '-failed-image-root') source = once(source, 'press=append testId="append"', 'press=pick(1) testId="retry"');
  if (selection === '-button-root' || selection === '-shared-root') {
    source = once(source, 'text `${edges}` testId="edges"', 'text `${edges}` testId="edges"\n            text `${picked}` testId="selected"');
  }
  if (selection === '-shared-root') {
    source = once(source, '            text `${picked}`', '            Card(n=-1, pick=pick)\n            Card(n=-2, pick=pick)\n            text `${picked}`');
    source += `
component Card(n: number, pick: action(number)):
  view:
    button press=pick(n):
      text n.toString() user-select="none"
`;
  }
  if (reportKey.has(selection)) {
    source = once(source, '  action fill', `  state first = "none"
  action moved(x: number, y: number, e: ScrollEvent):
    match e.firstVisibleKey:
      some(key):
        first = key
      none:
        first = "none"
  action fill`);
    source = once(source, '            text `${edges}`', '            text first testId="first"\n            text `${edges}`');
    source = once(source, ' reachend=reached', ' scroll=moved reachend=reached');
  }
  return once(source, ' testId="list":', list + ' testId="list":');
}

export function registerRoots(test, withPage, { fill, frames, mounted, scroll }) {
  for (const selection of roots.keys()) for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
    test(port + ' ' + mode + selection + ' mounts one row on each line near the viewport', () => withPage(port, mode, async page => {
      if (!selection.endsWith('-baked')) await fill(page, 84);
      await scroll(page, port, 960);
      await frames(page);
      const near = await mounted(page);
      expect(near).toContain(10);
      expect(near.length, 'rows near the viewport').toBeLessThan(14);
      if (reportKey.has(selection)) expect(await page.getByTestId('first').textContent()).toBe('10');
      const { width, rows } = await page.evaluate(() => ({
        width: document.querySelector('[data-testid=list]').clientWidth,
        rows: Array.from(document.querySelectorAll('[data-testid^=row-]'), row => {
          const { top, width } = row.getBoundingClientRect();
          return { top, width };
        }),
      }));
      for (const [i, row] of rows.slice(1).entries()) expect(row.top - rows[i].top, 'the next row starts below').toBeCloseTo(96, 0);
      if (selection === '-link-root') expect(rows[0].width, 'a link fills its row').toBeCloseTo(width, 0);
    }, selection));
  }
  for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
    test(port + ' ' + mode + '-hidden-image-root gives no space to a row whose image is hidden', () => withPage(port, mode, async page => {
      await page.route('**/row.svg?row=*', () => {});
      await fill(page, 84);
      await frames(page);
      expect(await mounted(page), 'row 1 takes no space before any image loads').toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
    }, '-hidden-image-root'));
  }
  for (const port of ['document', 'element']) for (const mode of ['release', 'development']) for (const selection of ['-late-image-root', '-clipped-image-root']) {
    test(port + ' ' + mode + selection + ' keeps the estimate of a row until its image loads or fails', () => withPage(port, mode, async page => {
      const held = Promise.withResolvers();
      await page.route('**/row.svg?row=*', async route => {
        await held.promise;
        if (selection === '-late-image-root' && route.request().url().endsWith('?row=1')) return route.abort();
        return route.continue();
      });
      await fill(page, 84);
      await frames(page);
      expect(await mounted(page), 'rows that wait for their images').toEqual([0, 1, 2, 3, 4, 5, 6]);
      held.resolve();
      // Row 1 takes no space, because its image failed or its own height hides it.
      await page.waitForFunction(() => {
        const [first, , third] = Array.from(document.querySelectorAll('[data-testid^=row-]'), row => row.getBoundingClientRect().top);
        return Math.round(third - first) === 96;
      });
      await frames(page);
      expect(await mounted(page), 'rows after the images').toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
    }, selection));
  }
  for (const mode of ['release', 'development']) {
    test(mode + '-failed-image-root keeps empty rows at both edges so new addresses load', () => withPage('element', mode, async page => {
      const height = px => page.addStyleTag({ content: `[data-testid=list]{height:${px}px!important}` });
      await height(48);
      let failures = 0;
      await page.route('**/row.svg?row=*', route => {
        if (route.request().url().endsWith('&retry=1')) return route.continue();
        failures++;
        return route.abort();
      });
      await fill(page, 84);
      await page.waitForFunction(() => document.querySelector('[data-testid=row-83]')?.complete &&
        document.querySelector('[data-k=window-rail]').offsetHeight === 0);
      expect(failures).toBe(84);
      expect(await mounted(page)).toHaveLength(84);
      // The port and two buffer rows end just before the six images that still fail.
      await height(76 * 96);
      await page.getByTestId('retry').evaluate(button => button.click());
      await page.waitForFunction(() => document.querySelector('[data-k=window-rail]').offsetHeight === 78 * 96);
      await frames(page);
      expect(await page.locator('[data-testid=list] img').evaluateAll(images =>
        images.filter(img => img.naturalWidth && img.offsetHeight === 96).map(img => img.dataset.testid)
      )).toEqual(Array.from({ length: 78 }, (_, i) => 'row-' + i));
      expect(await mounted(page)).toHaveLength(84);
      expect(failures).toBe(84);
    }, '-failed-image-root'));
  }
  for (const selection of ['-link-root', '-button-root', '-markdown-root', '-shared-root']) {
    test(selection + ' keeps focus off screen and activates the visible row', () => withPage('element', 'release', async page => {
      const target = i => {
        const row = page.getByTestId('row-' + i);
        if (selection === '-shared-root') return row.locator('button');
        if (selection === '-markdown-root') return row.locator('a');
        return row;
      };
      await fill(page, 84);
      await target(2).focus();
      await scroll(page, 'element', 40 * 96);
      await target(40).waitFor();
      expect(await mounted(page)).not.toContain(3);
      expect(await page.evaluate(() => document.activeElement.closest('[data-testid^=row-]')?.dataset.testid)).toBe('row-2');
      await target(40).click();
      if (selection === '-button-root' || selection === '-shared-root') {
        await page.getByTestId('selected').filter({ hasText: '40' }).waitFor();
      } else await page.getByTestId('detail').waitFor();
    }, selection));
  }
  test('sized images leave measured rows alone and only their list listens', () => withPage('element', 'development', async page => {
    const held = Promise.withResolvers();
    await page.route('**/row.svg?row=*', async route => {
      await held.promise;
      await route.continue();
    });
    const work = () => page.getByTestId('list').evaluate(list => list.windowRowWork.measurements);
    await fill(page, 84);
    await frames(page);
    const before = await work();
    held.resolve();
    await page.waitForFunction(() => document.images.length && [...document.images].every(img => img.complete));
    await frames(page);
    expect(await work()).toBe(before);
    expect(await page.evaluate(() => window.listListeners)).not.toContain('second');
  }, '-sized-images', () => {
    const listen = EventTarget.prototype.addEventListener;
    window.listListeners = [];
    EventTarget.prototype.addEventListener = function (type, ...args) {
      if (this.dataset?.k === 'window-rail' && ['load', 'error'].includes(type)) window.listListeners.push(this.parentElement.dataset.testid);
      return listen.call(this, type, ...args);
    };
  }));
}
