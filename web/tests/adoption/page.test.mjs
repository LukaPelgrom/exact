import {afterAll, beforeAll, expect, test} from 'bun:test';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {observedBrowser} from './observed-browser.mjs';
import {activationScript, publications, site} from './sites.mjs';

const pages = {
  branch: `type Page = { onLine: bool }
type VP = { width: number }
component App:
  state count = 0
  resource page = exactPage() as shape Page
  resource vp = exactViewport() as shape VP
  action increment:
    count = count + 1
  view:
    column:
      text \`\${count}\`
      if current(vp) && !page.onLine:
        text "Offline"
      else:
        button "Add" press=increment
      for i in [1, 2] key=i:
        input aria-label=\`Note \${i}\`
`,
  reverse: `type Page = { onLine: bool }
type VP = { width: number }
component App:
  state count = 0
  resource page = exactPage() as shape Page
  resource vp = exactViewport() as shape VP
  action increment:
    count = count + 1
  view:
    column:
      text \`\${count}\`
      for i in (page.onLine ? [2,1] : [1,2]) key=i:
        input aria-label=\`Note \${i}\`
      input aria-label="Tail"
`,
  badge: `type Page = { navigationType: string }
component App:
  resource page = exactPage() as shape Page
  view:
    column:
      for i in [1,2] key=i:
        Badge(ready=page.navigationType != "")
        input aria-label=\`Note \${i}\`

component Badge:
  props:
    ready: bool
  state initial = ready
  view:
    text (initial ? "Yes" : "No")
`,
  early: `type Page = { navigationType: string }
component App:
  resource page = exactPage() as shape Page
  state draft = ""
  state count = 0
  state log = ""
  action edit(v: string):
    draft = v
  action add:
    count = count + 1
    log = log + draft
  view:
    column:
      if page.navigationType == "":
        input value=draft input=edit aria-label="Draft"
        button "Add" press=add
      else:
        text "Ready"
      Badge(ready=page.navigationType != "")
      text \`\${draft}/\${count}/\${log}\`

component Badge:
  props:
    ready: bool
  state initial = ready
  view:
    text (initial ? "Yes" : "No")
`,
  choice: `type Page = { navigationType: string }
component App:
  resource page = exactPage() as shape Page
  state picked = ""
  action pick(v: string):
    picked = picked + v
  view:
    column:
      if page.navigationType == "":
        for name in ["blue"] key=name:
          Choice(name=name, pick=pick)
      text picked

component Choice:
  props:
    name: string
    pick: action(string)
  state initial = name
  view:
    button initial press=pick(initial)
`,
  retry: `type Page = { navigationType: string }
component App:
  resource page = exactPage() as shape Page
  state allowed = false
  derive value = 10 / ((page.navigationType != "" && !allowed) ? 0 : 1)
  action accept:
    allowed = true
  view:
    column:
      button "Accept" press=accept
      text \`\${value}\`
      Badge(ready=page.navigationType != "")

component Badge:
  props:
    ready: bool
  state initial = ready
  view:
    text (initial ? "Yes" : "No")
`,
  window: `type Page = { onLine: bool }
component App:
  resource page = exactPage() as shape Page
  view:
    list listStyle="none" virtualized=true height=200 estimated-item-height=100:
      for i in [1,2] key=i:
        column height=100:
          if page.onLine:
            text "Online"
          input aria-label=\`Note \${i}\`
`,
  persist: `component App:
  state ready = false persist
  state draft = "unrelated draft"
  view:
    column:
      for i in (ready ? [2,1] : [1,2]) key=i:
        input aria-label=\`Note \${i}\`
      input aria-label="Tail" value=draft
`,
};
pages.keptChoice = pages.choice.replace(`      if page.navigationType == "":
        for name in ["blue"] key=name:
          Choice`, `      for name in (page.navigationType == "" ? ["blue"] : ["green"]) key=1:
        Choice`);
pages.pending = pages.branch.replace('current(vp)', 'pending(page)');
pages.platform = pages.branch.replace('onLine: bool', 'platform: string, onLine: bool')
  .replace('current(vp)', 'page.platform == "web" && current(vp)');
pages.restored = pages.branch.replace('  state count', '  state ready = false persist\n  state mirror = ready\n  state count')
  .replace('current(vp) && !page.onLine', 'ready != mirror');
pages.nested = pages.reverse.replace('        input', '        for j in [1] key=j:\n          input');
pages.triple = pages.nested.replace('[2,1] : [1,2]', '[3,2,1] : [1,2,3]');
pages.retryRows = pages.reverse.replace('  action increment:', `  derive value = 10 / ((page.onLine && count == 0) ? 0 : 1)
  action increment:`).replace('text `${count}`', 'button "Accept" press=increment\n      text `${value}`');

const viewport = pages.badge.replace('component App:', 'type VP = { width: number }\ncomponent App:')
  .replace('  view:', '  resource vp = exactViewport() as shape VP\n  view:')
  .replace('        Badge(ready=page.navigationType != "")\n', '')
  .replace('      for i', '      Badge(ready=page.navigationType != "")\n      for i');
pages.viewport = viewport.replace('[1,2]', '(vp.width > 1000 ? [2,1] : [1,2])')
  .replace('\n\ncomponent Badge:', '\n      input aria-label="Tail"\n\ncomponent Badge:');
pages.resizeRetry = viewport.replace('  view:', `  derive value = 10 / ((page.navigationType != "" && vp.width > 1000) ? 0 : 1)
  view:`).replace('      Badge(', '      text `${value}`\n      Badge(');
pages.unrelated = pages.badge.replace('  view:', '  state good = true\n  view:')
  .replace('      for i', '      text (page.navigationType != "" ? "Loaded" : "Loading")\n      for i')
  .replace('ready=page.navigationType != ""', 'ready=good');

pages.routed = `routes nav:
  home "/" render=build
  other "/other" render=build
  notfound render=build
type Page = { navigationType: string }
component App:
  resource page = exactPage() as shape Page
  state chosen = ""
  action pick(value: string):
    chosen = chosen + value
  view:
    main navigationKey=\`\${top(nav).id}\`:
      text chosen
      for visit in stack(nav) key=visit.id:
        column navigationKey=\`\${visit.id}\`:
          if visit.name == "home":
            Choice(name=page.navigationType == "" ? "blue" : "green", pick=pick)

component Choice:${pages.choice.split("component Choice:")[1]}`;

for (const [kind, page] of Object.entries({localWrite: pages.keptChoice, visitWrite: pages.routed})) {
  pages[kind] = page.replace('  view:\n    button initial press=pick(initial)', `  derive value = 10 / (initial == "blue!" ? 0 : 1)
  action change:
    initial = initial + "!"
  view:
    column:
      button "Send" press=pick(initial)
      button "Change" press=change
      text initial
      text \`\${value}\``);
}
pages.retryLocals = pages.resizeRetry.replace('      Badge(ready=page.navigationType != "")\n', '')
  .replace('      for i', '      text (page.navigationType == "" ? "Waiting" : "Applied")\n      for i')
  .replace('        input', '        Badge(ready=page.navigationType != "")\n        input');
pages.blurRetry = pages.routed.split('type Page')[0] + pages.resizeRetry
  .replace('  derive value', '  state draft = ""\n  action clear:\n    draft = ""\n  derive value')
  .replace('    column:', '    main navigationKey=`${top(nav).id}`:')
  .replace('input aria-label', 'input blur=clear aria-label');

let browser, published;
beforeAll(async () => {
  published = publications(pages);
  browser = await observedBrowser();
}, 120_000);
afterAll(async () => {
  await browser?.close();
  published?.close();
});

for (const mode of ['release', 'development']) {
  for (const kind of Object.keys(pages)) test(`${kind} at first activation in ${mode}`, async () => {
    const dir = published.dirs.get(kind + '/' + mode);
    const server = site(dir, 'script');
    const page = await browser.newPage();
    try {
      const retry = ['resizeRetry', 'retryLocals', 'blurRetry'].includes(kind);
      const writeCase = ['localWrite', 'visitWrite'].includes(kind);
      if (kind === 'viewport' || retry) await page.setViewportSize({width:1280, height:800});
      const loaded = page.goto(server.url);
      await page.waitForSelector('input, button');
      if (writeCase) {
        for (const name of ['Send', 'Change', 'Send']) await page.getByRole('button', {name}).click();
      } else if (kind === 'early') {
        for (const edit of ['A', 'B']) {
          await page.getByLabel('Draft').fill(edit);
          await page.getByRole('button').click();
        }
      } else if (['choice', 'keptChoice', 'routed'].includes(kind)) {
        await page.getByRole('button').click();
        if (kind !== 'choice') await page.getByRole('button').click();
      } else if (kind !== 'retry') {
        if (['branch', 'pending', 'platform'].includes(kind)) expect(await page.innerText('body')).toBe('0\nOffline');
        if (kind === 'persist' || kind === 'restored') {
          const html = readFileSync(join(dir, 'index.html'), 'utf8');
          const [prefix] = html.match(/exact:persist:v1:\w+:/);
          await page.evaluate(key => localStorage.setItem(key, 'true'), prefix + 'ready');
        }
        await page.getByLabel('Note 1').fill('first draft');
        await page.getByLabel('Note 2').fill('second draft');
        const focused = kind === 'triple' ? 0 : 1;
        await page.getByLabel('Note ' + (focused + 1)).focus();
        await page.evaluate(i => {
          window.notes = [...document.querySelectorAll('input')];
          window.selected = notes[i];
          selected.setSelectionRange(1, 4, 'backward');
        }, focused);
      }
      server.release();
      await loaded;
      const text = () => page.innerText('body');
      if (kind === 'persist') {
        const html = readFileSync(join(dir, 'index.html'), 'utf8');
        const {bodyStart, end} = activationScript(html);
        expect(html.slice(bodyStart, end).match(/unrelated draft/g)).toHaveLength(1);
      }
      if (writeCase) {
        const picked = () => page.getByText(/^blue/).innerText();
        expect(await picked()).toBe('blueblue');
        await page.getByRole('button', {name:'Send'}).click();
        return expect(await picked()).toBe('bluebluegreen');
      }
      if (kind === 'early') return expect(await text()).toBe('Ready\nYes\nB/2/AB');
      if (kind === 'choice') {
        expect(await page.locator('button').count()).toBe(0);
        return expect(await text()).toBe('blue');
      }
      if (kind === 'keptChoice' || kind === 'routed') {
        const output = value => kind === 'routed' ? value + '\ngreen' : 'green\n' + value;
        expect(await text()).toBe(output('blueblue'));
        await page.getByRole('button').click();
        return expect(await text()).toBe(output('bluebluegreen'));
      }
      if (kind === 'retry') {
        expect(await text()).toBe('Accept\n10\nNo');
        await page.getByRole('button').click();
        return expect(await text()).toBe('Accept\n10\nYes');
      }
      if (kind === 'retryRows') {
        expect(await text()).toBe('Accept\n10');
        await page.getByRole('button').evaluate(node => node.click());
      }
      if (['branch', 'pending', 'platform', 'restored'].includes(kind)) {
        await page.getByRole('button', {name:'Add'}).evaluate(node => node.click());
        expect(await text()).toBe('1\nAdd');
      }
      if (kind === 'unrelated') expect(await text()).toBe('Loaded\nYes\nYes');
      if (kind === 'unrelated' || kind === 'blurRetry') {
        expect(readFileSync(join(dir, 'index.html'), 'utf8').includes('awaitingSample')).toBe(false);
      }
      if (retry) {
        const locals = kind === 'retryLocals';
        expect(await text()).toBe(locals ? '10\nWaiting\nNo\nNo' : '10\nNo');
        await page.evaluate(() => {
          window.writes = 0;
          window.stamps = new MutationObserver(records => writes += records.length);
          stamps.observe(selected, {attributes:true, attributeFilter:['data-k']});
        });
        await page.setViewportSize({width:600, height:800});
        await page.getByText(locals ? 'Applied' : 'Yes', {exact:true}).waitFor();
        if (locals) expect(await text()).toBe('10\nApplied\nYes\nYes');
        expect(await page.evaluate(() => writes + stamps.takeRecords().length)).toBe(0);
      }
      if (kind === 'viewport') expect(await text()).toBe('Yes');
      if (kind === 'badge') expect(await text()).toBe('Yes\nYes');
      if (kind === 'window') expect(await text()).toBe('Online\nOnline');
      const reverse = ['reverse', 'viewport', 'persist', 'nested', 'retryRows'].includes(kind);
      expect(await page.evaluate(() => {
        const note = selected;
        return [
          [...document.querySelectorAll('input')].map(node => notes.indexOf(node)),
          ...notes.slice(0, 2).map(node => [node.ariaLabel, node.value]),
          note === document.activeElement, note.selectionStart, note.selectionEnd, note.selectionDirection,
        ];
      })).toEqual([kind === 'triple' ? [2, 1, 0, 3] : reverse ? [1, 0, 2] : [0, 1], ['Note 1', 'first draft'], ['Note 2', 'second draft'],
        true, 1, 4, 'backward']);
    } finally {
      server.close();
      await page.close();
    }
  });
}
