import {readFileSync} from 'node:fs';
import { expect } from 'bun:test';

export function tooltipFixture() {
  return readFileSync(new URL('../fixtures/tooltip/app.contract', import.meta.url), 'utf8');
}

export async function tooltipContent(page, url) {
  await page.goto(url.href);
  await page.clock.install();
  const open = page.locator('[role=tooltip]:popover-open');
  for (const modal of [false, true]) {
    if (modal) await page.getByRole('button', { name: 'Open' }).click();
    const scope = modal ? page.getByRole('dialog') : page;
    const anchor = scope.getByRole('button', { name: 'One', exact: true });
    const enter = () => anchor.dispatchEvent('pointerover');
    const leave = () => anchor.dispatchEvent('pointerout');
    const change = name => scope.getByRole('button', { name }).evaluate(node => node.click());
    await change('Expand hint');
    await enter();
    await page.clock.runFor(380);
    const size = await open.boundingBox({timeout:1000});
    expect(size.width).toBeLessThanOrEqual(295);
    expect(size.height).toBeGreaterThan(40);
    await leave();
    await enter();
    await change('Clear hint');
    await page.clock.runFor(380);
    expect(await open.count()).toBe(0);
    await anchor.evaluate(node => {
      const tip = document.getElementById(node.getAttribute('aria-describedby'));
      const image = document.createElement('img');
      image.alt = 'Pattern preview';
      image.src = 'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"/>';
      tip.append(image);
    });
    await enter();
    await page.clock.runFor(380);
    expect(await open.getByRole('img', {name:'Pattern preview'}).count()).toBe(1);
    await open.locator('img').evaluate(node => node.remove());
    expect(await open.count()).toBe(0);
  }
}

export async function intrinsicWidths(publish, visit) {
  const names = ['max-content', 'fit-content', 'min-content'];
  const row = (name, width) => `      view testId="${name}" ${width}:
        text "Short sample"`;
  const source = ['component App:', '  view:', '    column width=420:',
    ...names.map(name => row(name, `width="${name}"`)), row('numeric', 'width=120'), row('automatic', ''),
    '      button "Show" aria-controls="hint"',
    '      text "A longer hint that wraps within the authored maximum width" id="hint" role="tooltip" popover="manual" width="fit-content" max-width=136',
  ].join('\n');
  await visit(publish('intrinsic-widths', source, false), async (page, url) => {
    await page.goto(url.href);
    const widths = await page.evaluate(names => names.map(name => {
      const box = document.querySelector(`[data-testid="${name}"]`);
      const actual = box.getBoundingClientRect().width;
      box.style.width = name;
      return [actual, box.getBoundingClientRect().width];
    }), names);
    for (const [actual, expected] of widths) {
      expect(actual).toBe(expected);
      expect(actual).toBeLessThan(420);
    }
    expect(widths[2][0]).toBeLessThan(widths[0][0]);
    expect((await page.getByTestId('numeric').boundingBox()).width).toBe(120);
    expect((await page.getByTestId('automatic').boundingBox()).width).toBe(420);
    await page.clock.install();
    await page.getByRole('button', {name:'Show'}).dispatchEvent('pointerover');
    await page.clock.runFor(380);
    const hint = page.locator('#hint:popover-open');
    const bounds = await hint.boundingBox();
    expect(bounds.width).toBeLessThanOrEqual(136);
    expect(bounds.x).toBeGreaterThanOrEqual(0);
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(page.viewportSize().width);
    expect(await hint.evaluate(node => node.style.width)).toBe('fit-content');
  });
}

export async function interestHints(build, visit, engine, mounted) {
  const source = `component App:
  state rows: string[2] = ["a", "b"]
  state saved = ""
  action save(label: string):
    saved = label
    rows = ["b", "a"]
  view:
    main:
      column height=52 overflow-y="scroll" width=240 testId="clip":
        for label in rows key=label:
          row:
            button label interestfor="tip" width=100 height=24 press=save(label)
            a "Help" href="https://example.org" interestfor="tip" width=80 height=24
            text ("Save " + label) id="tip" popover="hint" padding=5
        view height=80
      text saved testId="saved"
      button "Pin" interestfor="pin" popovertarget="pin"
      text "Pinned" id="pin" popover="hint"
`;
  const {result, out} = build(`interest-${engine}-${mounted}`, source, false, {
    'app.json': JSON.stringify({name: 'Hints', app: {id: 'dev.exact.hints', name: 'Hints'},
      web_mounted_references: mounted, web_tooltips: {hover_delay_ms: 500}}),
  });
  expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
  await visit(readFileSync(out + '/index.html', 'utf8'), async (page, url) => {
    await page.clock.install();
    await page.clock.pauseAt(new Date(Date.now() + 1000));
    await page.goto(url.href);
    const open = page.locator(':popover-open');
    const second = page.getByRole('button', {name: 'b', exact: true});
    // A browser can support popovers but reflect an unknown mode as manual.
    await page.getByText('Save b').evaluate(tip => Object.defineProperty(tip, 'popover', {value: 'manual'}));
    const moveTo = async target => {
      const r = await target.boundingBox();
      await page.mouse.move(r.x + r.width / 2, r.y + r.height / 2);
    };
    await page.mouse.move(400, 200);
    await moveTo(second);
    await page.clock.runFor(499);
    expect(await open.count()).toBe(0);
    await page.clock.runFor(1);
    expect(await open.allTextContents()).toEqual(['Save b']);
    expect(await open.evaluate(tip => getComputedStyle(tip).pointerEvents)).toBe('none');
    const clip = await page.getByTestId('clip').boundingBox(), tip = await open.boundingBox();
    expect(tip.y + tip.height).toBeGreaterThan(clip.y + clip.height);
    await page.mouse.move(400, 200);
    expect(await open.count()).toBe(0);
    await moveTo(page.locator('a').first());
    await page.clock.runFor(500);
    expect(await open.allTextContents()).toEqual(['Save a']);
    await page.mouse.move(400, 200);
    await page.keyboard.press(engine === 'webkit' ? 'Alt+Tab' : 'Tab');
    if (await page.getByTestId('clip').evaluate(el => el === document.activeElement))
      await page.keyboard.press(engine === 'webkit' ? 'Alt+Tab' : 'Tab');
    await page.clock.runFor(180);
    expect(await open.allTextContents()).toEqual(['Save a']);
    await page.keyboard.press('Escape');
    expect(await open.count()).toBe(0);
    expect(await page.locator('button:focus').textContent({timeout: 1000})).toBe('a');
    await page.keyboard.press('Enter');
    expect(await page.getByTestId('saved').textContent()).toBe('a');
    await second.dispatchEvent('pointerover', {pointerType: 'touch'});
    await page.clock.runFor(500);
    expect(await open.count()).toBe(0);
    await moveTo(second);
    await page.clock.runFor(500);
    expect(await open.allTextContents()).toEqual(['Save b']);
    const pin = page.getByRole('button', {name: 'Pin'});
    await moveTo(pin);
    await pin.evaluate(el => el.click());
    await page.clock.runFor(500);
    await page.mouse.move(400, 200);
    expect(await open.allTextContents()).toEqual(['Pinned']);
  });
}

export async function interestCopies(build, visit, mounted) {
  const source = readFileSync(new URL('../../../engine/core-engine/tests/fixtures/interest-copies.contract', import.meta.url), 'utf8');
  const {result, out} = build('interest-copies-' + mounted, source, false, {
    'app.json': JSON.stringify({name: 'Hints', app: {id: 'dev.exact.hints', name: 'Hints'}, web_mounted_references: mounted}),
  });
  expect(result.exitCode, result.stdout.toString()).toBe(0);
  await visit(readFileSync(out + '/index.html', 'utf8'), async (page, url) => {
    await page.clock.install();
    await page.goto(url.href);
    for (const name of ['First', 'Second', 'Third', 'Fourth']) {
      const button = page.getByTestId(name);
      await button.dispatchEvent('pointerover');
      await page.clock.runFor(380);
      expect(await page.locator(':popover-open').allTextContents()).toEqual(['Help ' + name]);
      if (name === 'First' || name === 'Second')
        expect(await button.getAttribute('aria-describedby')).toBe(await page.getByTestId('tip' + name).getAttribute('id'));
      await button.dispatchEvent('pointerout');
    }
  });
}

export async function keyboardPress(publish, visit) {
  const source = `component App:
  state count = 0
  action save:
    count = count + 1
  view:
    column:
      button "Save" interestfor="tip" press=save
      text "Save draft" id="tip" popover="hint"
      button "Send" aria-describedby="manual" press=save
      text "Send draft" id="manual" popover="manual" role="tooltip"
      text count.toString() testId="count"
`;
  await visit(publish('keyboard-hints', source, false), async (page, url) => {
    await page.clock.install();
    await page.clock.pauseAt(new Date(Date.now() + 1000));
    await page.goto(url.href);
    const open = page.locator(':popover-open');
    for (const key of ['Enter', 'Space']) for (const delay of [0, 180]) for (const name of ['Save', 'Send']) {
      await page.getByRole('button', {name}).focus();
      await page.clock.runFor(delay);
      expect(await open.count()).toBe(delay ? 1 : 0);
      await page.keyboard.down(key);
      await page.clock.runFor(180);
      expect(await open.count(), name + ' ' + key + ' at ' + delay + ' ms').toBe(0);
      await page.keyboard.up(key);
    }
    expect(await page.getByTestId('count').textContent()).toBe('8');
  });
}
