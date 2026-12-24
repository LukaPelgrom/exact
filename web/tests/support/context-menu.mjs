import {expect} from 'bun:test';

export const contextMenu = `component App:
  state said = ""
  state turns = ""
  action aim:
    said = said + "aim "
  action choose:
    said = said + "choose "
    hidePopover("menu")
  action outside:
    said = said + "outside "
  action turned(event: ToggleEvent):
    turns = turns + event.oldState + "-" + event.newState + " "
  view:
    column:
      link href="https://example.org/detail" contextmenu=aim contextPopover="menu" testId="row":
        text "Row"
      button "Outside" pointerup=outside testId="outside"
      button "Open" popovertarget="menu" testId="opener"
      input aria-label="Field" testId="field"
      column id="menu" popover="auto" role="menu" aria-label="Row" toggle=turned:
        button "Delete" press=choose testId="item"
        button "Move" pointerup=choose testId="drag"
        button "Close" popovertarget="menu" popovertargetaction="hide" testId="close"
        column id="more" popover="auto" testId="more":
          text "More"
      column id="side" popover="auto" testId="side":
        text "Side"
      text said testId="said"
      text turns testId="turns"
`;
// The menu stays open through the release of the press that opened it, and the app hears only of
// what a person does.
export async function staysOpen(page, engine) {
  const text = id => page.getByTestId(id).textContent();
  const open = () => page.getByTestId('item').isVisible();
  const active = () => page.evaluate(() => document.activeElement.dataset.testid ?? 'body');
  const aim = async id => {
    const box = await page.getByTestId(id).boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  };
  const press = async () => {
    await aim('row');
    await page.mouse.down({button:'right'});
    expect(await open()).toBe(true);
    expect(await active()).toBe('item');
    await page.evaluate(() => { moves.length = 0; });
  };
  const release = () => page.mouse.up({button:'right'});
  // A browser merges the `toggle` of a close and of an opening that follows it too soon.
  const told = () => page.evaluate(() => new Promise(done => requestAnimationFrame(() => setTimeout(done))));
  await page.evaluate(() => {
    window.moves = [];
    const row = document.querySelector('[data-testid=row]');
    row.addEventListener('contextmenu', () => { window.before = document.activeElement.dataset.testid ?? 'body'; }, true);
    for (const type of ['focus','blur','focusin','focusout','change'])
      document.addEventListener(type, e => moves.push(type + ' ' + e.target.dataset?.testid), true);
  });
  for (const over of ['row','outside','row']) {
    await press();
    await aim(over);
    await release();
    expect(await open()).toBe(true);
    expect(await active()).toBe('item');
    expect(await page.evaluate(() => moves)).toEqual([]);
  }
  expect(await text('said')).toBe('aim aim outside aim ');
  // A browser merges the `toggle` of an opening and of a close that follows it too soon.
  await page.waitForFunction(() => document.querySelector('[data-testid=turns]').textContent === 'closed-open ');
  await page.keyboard.press('Escape');
  expect(await open()).toBe(false);
  await page.waitForFunction(() => (document.activeElement.dataset.testid ?? 'body') === before);
  await page.waitForFunction(() => document.querySelector('[data-testid=turns]').textContent.includes('open-closed'));
  expect(await text('turns')).toBe('closed-open open-closed ');
  await press();
  await release();
  await page.mouse.click(700, 500);
  expect(await open()).toBe(false);
  // A row that keeps the focus where it is on a press: the second press finds it in the menu.
  await page.evaluate(() => document.querySelector('[data-testid=row]').addEventListener('mousedown', e => e.preventDefault()));
  await page.getByTestId('outside').focus();
  for (let presses = 0; presses < 2; presses++) {
    await press();
    await release();
  }
  await page.keyboard.press('Escape');
  expect(await open()).toBe(false);
  await page.waitForFunction(() => document.activeElement.dataset.testid === 'outside');
  // The next time a button opens the same menu, and Escape gives the focus back to that button.
  await page.getByTestId('opener').focus();
  await page.keyboard.press('Enter');
  await page.getByTestId('item').focus();
  await press();
  await release();
  await page.keyboard.press('Escape');
  expect(await open()).toBe(false);
  await page.waitForFunction(() => document.activeElement.dataset.testid === 'opener');
  // An Escape that the page uses for something else does not close the menu.
  await press();
  await page.evaluate(() => addEventListener('keydown', e => e.preventDefault(), {once:true}));
  await page.keyboard.down('Escape');
  await release();
  await page.keyboard.up('Escape');
  expect(await open()).toBe(true);
  await page.keyboard.press('Escape');
  // The menu comes back with the focus it had. A field outside it keeps the focus and its draft.
  for (const id of ['drag','field']) {
    await press();
    await page.getByTestId(id).focus();
    if (id === 'field') await page.keyboard.type('a');
    await page.evaluate(() => { moves.length = 0; });
    await release();
    expect(await page.evaluate(() => moves)).toEqual([]);
    expect(await open()).toBe(id === 'drag' || engine === 'chromium');
    expect(await active()).toBe(id);
    await page.keyboard.press('Escape');
    expect(await open()).toBe(false);
  }
  // Escape closes the popover inside or beside the menu, so the menu is still open when the button comes up.
  for (const [key, id] of [['Escape','more'],['Escape','side'],[null,'more']]) {
    await told();
    await press();
    await told();
    const turns = await text('turns');
    await page.evaluate(id => document.querySelector(`[data-testid=${id}]`).showPopover({source:document.querySelector('[data-testid=item]')}), id);
    if (key) await page.keyboard.down(key);
    await release();
    if (key) await page.keyboard.up(key);
    await told();
    expect(await open()).toBe(true);
    expect(await text('turns')).toBe(turns);
    // Chromium has no light dismiss on the release of this button.
    if (key || engine !== 'chromium') expect(await page.getByTestId(id).isVisible()).toBe(false);
    await page.evaluate(id => document.querySelector(`[data-testid=${id}]`).hidePopover(), id);
  }
  // The release that shows the menu again also runs a handler that closes it, or closes and opens it.
  for (const again of [false,true]) {
    await press();
    await told();
    const turns = await text('turns');
    await page.evaluate(again => document.querySelector('[data-testid=outside]').addEventListener('pointerup', () => {
      const menu = document.querySelector('[role=menu]');
      menu.hidePopover();
      if (again) menu.showPopover();
    }, {once:true}), again);
    await aim('outside');
    await release();
    await told();
    expect(await open()).toBe(again);
    expect(await text('turns')).toBe(turns + (again ? 'open-open ' : 'open-closed '));
    if (again) await page.keyboard.press('Escape');
  }
  // A second button outside the menu dismisses it, except in Chromium, also where a press moves no focus.
  await press();
  await page.evaluate(() => addEventListener('mousedown', e => e.preventDefault(), {once:true}));
  await page.mouse.move(700, 500);
  await page.mouse.down();
  await release();
  await page.mouse.up();
  if (engine !== 'chromium') expect(await open()).toBe(false);
  // While the page is busy, the button comes up before the menu closes, and the page hears of the
  // release after that. Firefox delivers a release ahead of a key that waits.
  for (const way of ['Escape','Enter','script']) {
    await press();
    if (way === 'Enter') await page.getByTestId('close').focus();
    const started = page.waitForEvent('console', {predicate:message => message.text() === 'busy'});
    const busy = page.evaluate(script => {
      const menu = document.querySelector('[role=menu]');
      const once = {capture:true, once:true};
      let closing = false, hidden;
      window.late = undefined;
      addEventListener('keydown', () => { closing = true; }, once);
      menu.addEventListener('beforetoggle', e => { hidden = closing && e.timeStamp; }, once);
      addEventListener('pointerup', e => { late = e.timeStamp < hidden; }, once);
      console.log('busy');
      const until = performance.now() + 200;
      while (performance.now() < until);
      if (!script) return;
      closing = true;
      menu.hidePopover();
    }, way === 'script');
    await started;
    await Promise.all([busy, way === 'script' || page.keyboard.press(way), release()]);
    await page.waitForFunction(() => late !== undefined);
    expect(await open()).toBe(false);
    expect(await page.evaluate(() => late)).toBe(way === 'script' || engine !== 'firefox');
  }
  await press();
  await aim('drag');
  await release();
  expect((await text('said')).split(' ').filter(word => word === 'choose')).toHaveLength(1);
  expect(await open()).toBe(false);
  // A menu with nothing to focus leaves the focus and the draft in the field.
  await page.evaluate(() => { for (const item of document.querySelectorAll('[role=menu] button')) item.disabled = true; });
  await page.getByTestId('field').click();
  await page.keyboard.type('b');
  await aim('row');
  await page.mouse.down({button:'right'});
  await page.evaluate(() => { moves.length = 0; });
  await release();
  expect(await page.evaluate(() => moves)).toEqual([]);
  expect(await open()).toBe(true);
  expect(await active()).toBe('field');
  await page.keyboard.press('Escape');
  // A page that removes the menu on a blur still hears of the focus after that.
  await page.evaluate(() => {
    for (const item of document.querySelectorAll('[role=menu] button')) item.disabled = false;
    addEventListener('blur', e => { if (e.target.closest?.('[role=menu]')) e.target.closest('[role=menu]').remove(); }, true);
  });
  await press();
  await release();
  await page.getByTestId('outside').focus();
  expect(await page.evaluate(() => moves)).toContain('focus outside');
}
// Focus that moves inside a shadow root never reaches the window.
export async function staysOpenInShadow(page, engine) {
  const active = () => page.evaluate(() => shadow.activeElement?.dataset.testid);
  await page.getByTestId('outside').focus();
  await page.evaluate(() => {
    window.moves = [];
    window.shadow = document.getElementById('host').shadowRoot;
    const row = shadow.querySelector('[data-testid=row]');
    row.addEventListener('mousedown', e => e.preventDefault());
    for (const type of ['focus','blur','focusin','focusout'])
      row.parentNode.addEventListener(type, e => moves.push(type + ' ' + e.target.dataset.testid), true);
  });
  await page.getByTestId('row').hover();
  // The second press finds the focus in the menu.
  for (let presses = 0; presses < 2; presses++) {
    await page.mouse.down({button:'right'});
    expect(await page.getByTestId('item').isVisible()).toBe(true);
    await page.evaluate(() => { moves.length = 0; });
    await page.mouse.up({button:'right'});
    expect(await page.evaluate(() => moves)).toEqual([]);
    expect(await page.getByTestId('item').isVisible()).toBe(true);
    expect(await active()).toBe('item');
  }
  // The app hears of the opening before Escape, or the browser merges the two events.
  await page.waitForFunction(() => shadow.querySelector('[data-testid=turns]').textContent === 'closed-open ');
  await page.keyboard.press('Escape');
  expect(await page.getByTestId('item').isVisible()).toBe(false);
  await page.waitForFunction(() => shadow.querySelector('[data-testid=turns]').textContent.includes('open-closed'));
  expect(await page.getByTestId('turns').textContent()).toBe('closed-open open-closed ');
  // Chromium leaves the focus on the body here, with or without a release before.
  if (engine !== 'chromium') expect(await active()).toBe('outside');
}
