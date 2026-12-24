import {expect} from 'bun:test';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';

export async function appShortcuts(build, visit, engine, dev) {
  const contract = readFileSync(new URL('../fixtures/shortcuts/app.contract', import.meta.url), 'utf8');
  const manifest = {
    name: 'Shortcuts', app: {id:'dev.exact.shortcuts',name:'Shortcuts'},
    web_shortcuts: {in_editors:['Control+k','Meta+k'], repeat:['ArrowRight','.',','], when_hidden:['next-frame','back-frame']},
  };
  const {result,out} = build('shortcuts-'+engine+'-'+dev, contract, dev, {'app.json': JSON.stringify(manifest)});
  expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
  await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
    await page.goto(url.href);
    const button = page.getByTestId('toolbar'), field = page.getByRole('textbox');
    const values = () => page.evaluate(() => ['played','edited','stepped'].map(id =>
      Number(document.querySelector('[data-testid="'+id+'"]').textContent)));
    const press = async (keys, counts) => {
      for (const key of keys) await page.keyboard.press(key);
      expect(await values()).toEqual(counts);
    };
    await press(['Space'], [1,0,0]);
    await button.click();
    await press(['Space'], [2,1,0]);
    await press(['Tab','Shift+Tab','Space'], [2,2,0]);
    await field.focus();
    await page.keyboard.type('a b');
    expect(await field.inputValue()).toBe('a b');
    await page.keyboard.press(process.platform === 'darwin' ? 'Meta+z' : 'Control+z');
    expect(await field.inputValue()).toBe('');
    expect(await values()).toEqual([2,2,0]);
    await press(['Control+k'], [2,3,0]);
    await field.evaluate(n => n.blur());
    const hold = async key => {
      await page.keyboard.down(key);
      await page.keyboard.down(key);
      await page.keyboard.up(key);
    };
    await hold('ArrowRight');
    expect(await values()).toEqual([2,3,2]);
    await hold('Space');
    expect(await values()).toEqual([3,3,2]);
    const ignored = await page.evaluate(() => {
      const space = {key:' ', code:'Space', bubbles:true, cancelable:true};
      const fire = init => document.body.dispatchEvent(new KeyboardEvent('keydown', {...space, ...init}));
      const composing = fire({isComposing:true});
      const candidate = fire({keyCode:229});
      // Autofill sends a keydown that is a plain event.
      const errors = [];
      addEventListener('error', e => errors.push(e.message));
      document.querySelector('input').dispatchEvent(new Event('keydown', {bubbles:true}));
      document.body.addEventListener('keydown', e => e.preventDefault(), {once:true});
      return [composing, candidate, fire({}), errors];
    });
    expect(ignored).toEqual([true,true,false,[]]);
    expect(await values()).toEqual([3,3,2]);
    for (const chord of ['.', ',']) await hold(chord);
    await press(['p'], [3,3,6]);
    await field.focus();
    await press(['.'], [3,3,6]);
    await field.evaluate(n => n.blur());
    await page.getByRole('button',{name:'Toggle toolbar'}).click();
    await press([','], [3,3,7]);
    await press(['.'], [3,4,7]);
    await page.getByRole('button',{name:'Toggle toolbar'}).click();
    const more = page.getByRole('button',{name:'More'});
    const choice = page.getByRole('button',{name:'Choice'});
    await more.press('Enter');
    await choice.waitFor();
    await choice.focus();
    await press(['Escape'], [3,4,7]);
    await choice.waitFor({state:'hidden'});
    expect(await more.evaluate(node => node === document.activeElement)).toBe(true);
    await press(['Escape'], [3,5,7]);
    const hint = page.locator('#hint');
    await hint.evaluate(node => node.showPopover());
    await press(['Shift+Escape'], [3,6,7]);
    expect(await hint.isVisible()).toBe(true);
    await press(['Escape'], [3,6,7]);
    await hint.waitFor({state:'hidden'});
    // Browsers treat unrecognized popover values as manual.
    for (const [id, edits] of [['manual',7], ['fallback',8]]) {
      const panel = page.locator('#'+id);
      await panel.evaluate(node => node.showPopover());
      await press(['Escape'], [3,edits,7]);
      expect(await panel.isVisible()).toBe(true);
      await panel.evaluate(node => node.hidePopover());
    }
    await page.getByRole('button',{name:'Dialog'}).click();
    await press(['Space','.'], [3,9,7]);
    await press(['ArrowRight'], [3,9,7]);
    expect(await page.getByRole('dialog').isVisible()).toBe(false);
    await press(['ArrowRight'], [3,9,8]);
  });
}
