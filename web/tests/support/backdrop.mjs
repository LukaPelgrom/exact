import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { once, rejectionMessage } from './differential.mjs';

export function registerBackdrops(build, publish, visit) {
  test('modal backdrop tint and blur stay behind the dialog across Escape and reopen', async () => {
    const source = `component App:
  action show:
    showModal("library")
  view:
    column:
      button "Open" press=show
      view backdrop-filter="blur(4px)" testId="preview":
        text "Preview"
      dialog id="library":
        ::backdrop:
          background-color="#33333380"
          backdrop-filter="blur(6px)"
        input aria-label="Search"
`;
    const html = publish('backdrop', source, false);
    await visit(html, async (page, url) => {
      await page.goto(url.href);
      const open = page.getByRole('button');
      const dialog = page.getByRole('dialog');
      await page.getByTestId('preview').evaluate(n => {
        n.style.backgroundImage = 'repeating-linear-gradient(90deg, black 0 1px, white 1px 3px)';
        n.animate({ backgroundPositionX: ['0px', '30px'] }, { duration: 1000, iterations: Infinity });
      });
      const field = page.getByRole('textbox');
      expect(await page.getByTestId('preview').evaluate(n => getComputedStyle(n).backdropFilter)).toBe('blur(4px)');
      for (let i = 0; i < 2; i++) {
        await open.click();
        expect(await dialog.evaluate(n => {
          const part = getComputedStyle(n, '::backdrop');
          return [n.matches(':modal'), part.backgroundColor, part.backdropFilter,
            getComputedStyle(n).filter, getComputedStyle(n).backdropFilter];
        })).toEqual([true, 'rgba(51, 51, 51, 0.5)', 'blur(6px)', 'none', 'none']);
        await open.evaluate(n => n.focus());
        expect(await field.evaluate(n => document.activeElement === n)).toBe(true);
        await page.keyboard.press('Escape');
        await dialog.waitFor({ state: 'hidden' });
        expect(await open.evaluate(n => document.activeElement === n)).toBe(true);
      }
    });
    const invalid = [
      source.replace('dialog id="library"', 'view id="library"'),
      source.replace('#33333380', '#333333;opacity:0'),
      ...['blur(-1px)', 'blur(64.1px)', 'url(/filter)'].map(value => source.replace('blur(6px)', value)),
    ];
    for (const [i, bad] of invalid.entries()) {
      const { result } = build('invalid-backdrop-' + i, bad, false);
      expect(result.exitCode).toBe(1);
      expect(result.stdout.toString()).toContain('::backdrop');
    }
  });

  const source = `style Editor:
  ::backdrop:
    background-color="surface.dim"
    backdrop-filter="blur(6px)"

component App:
  action show:
    showModal("editor")
  view:
    column:
      button "Open" press=show
      dialog id="editor" class=Editor height=120 overflow="auto":
        input aria-label="Draft"
        view min-height=360
`;
  const pair = 'light-dark(#00000066, #00000099)';
  const design = { 'app.forma': `forma dialog\n\ntheme\n  surface.dim = ${pair}\n` };
  const light = 'rgba(0, 0, 0, 0.4)', dark = 'rgba(0, 0, 0, 0.6)';
  for (const [name, app, expected] of [
    ['token', source, [light, dark, light]],
    ['parameter', source.replace('style Editor:', 'style Editor(space: number):\n  padding=space')
      .replace('class=Editor', 'style=[Editor(12)]'), [light, dark, light]],
    ['override', source.replace('class=Editor', 'class=Editor color-scheme="dark"'), [dark, dark, dark]],
    ['inline', source.replace('surface.dim', '#ffffff').replace('        input',
      `        ::backdrop:\n          background-color="${pair}"\n        input`), [light, dark, light]],
  ]) {
    test(`modal backdrop follows the dialog scheme without replacing its editor (${name})`, async () => {
      const { result, out } = build('backdrop-' + name, app, false, design);
      expect(result.exitCode, result.stdout.toString()).toBe(0);
      const html = readFileSync(join(out, 'index.html'), 'utf8');
      expect(html).not.toContain('data-exact-backdrop-color');
      const check = pageHtml => visit(pageHtml, async (page, url) => {
        await page.emulateMedia({ colorScheme: 'light' });
        await page.goto(url.href);
        await page.getByRole('button').click();
        await page.getByRole('textbox').fill('half-typed');
        const editor = await page.getByRole('dialog').evaluateHandle(dialog => {
          dialog.scrollTop = 27;
          return { dialog, field: dialog.querySelector('input') };
        });
        for (const [i, colorScheme] of ['light', 'dark', 'light'].entries()) {
          await page.emulateMedia({ colorScheme });
          await page.waitForFunction(s => matchMedia(`(prefers-color-scheme: ${s})`).matches, colorScheme);
          const state = await editor.evaluate(({ dialog, field }) => {
            const part = getComputedStyle(dialog, '::backdrop');
            return {
              tint: part.backgroundColor, blur: part.backdropFilter,
              sameModal: document.querySelector(':modal') === dialog,
              focused: document.activeElement === field, draft: field.value, scroll: dialog.scrollTop,
            };
          });
          expect(state, `open editor in ${colorScheme}`).toEqual({
            tint: expected[i], blur: 'blur(6px)', sameModal: true, focused: true, draft: 'half-typed', scroll: 27,
          });
        }
      });
      await check(html);
      if (name === 'token') {
        const frozen = once(html, pair, '#00000066');
        expect(await rejectionMessage(check(frozen))).toContain('open editor in dark');
      }
    });
  }
}
