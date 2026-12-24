import {fixtureReady} from './browser.mjs';
import {expect, test} from 'bun:test';

const item = `component Item(label: string):
  view:
    column:
      input aria-label=label testId=label
`;
const type = `<script>globalThis.fetch=()=>new Promise(resolve=>{
  globalThis.answer=body=>resolve(new Response(JSON.stringify(body)));});
  globalThis.published=[...document.querySelectorAll('[data-k]')];
  document.querySelectorAll('input').forEach((node,index)=>node.value='typed'+index);</script>`;
const seed = html => html.replace(/<script(?![\s\S]*<script)/, `${type}<script`);
const read = p => p.evaluate(`[[...document.querySelectorAll('[data-testid]')].map(node => node.dataset.testid).join(),
  [...document.querySelectorAll('input')].map(node => node.value).join(),
  published.filter(node => !node.isConnected).length, document.querySelectorAll('[data-k]').length - published.length]`);

export function registerPublishedRows({mode, page}) {
  test(`${mode} rows known at build appear once beside a pending resource`, async () => {
    const field = 'input aria-label=name testId=name';
    const names = '["a", "b", "c"]';
    const nested = {
      rows: `(reply.length == 0 ? ${names} : reply)`,
      row: 'for part in ["1", "2"] key=part:\n          input aria-label=part testId=`${name}${part}`',
      order: 'a1,a2,b1,b2,c1,c2',
    };
    const cases = {
      constants: {rows: names, order: 'a,b,c'},
      'rows until the reply': {rows: `(reply.length == 0 ? ${names} : reply)`, order: 'a,b,c', replied: 'c,x'},
      'initial state': {rows: 'items', order: 'a,b,c'},
      'repeated and quoted keys': {rows: '["a", "a", "\\"<&", ""]', order: 'a,a,"<&,'},
      numbers: {rows: '[0, -1.5, 1e21]', row: 'input aria-label="n" testId=`${name}`', order: '0,-1.5,1e+21'},
      'nested rows': {
        rows: '["a", "b"]', order: 'a1,a2,b1,b2',
        row: 'column:\n          for part in ["1", "2"] key=part:\n            input aria-label=part testId=`${name}${part}`',
      },
      'reordered outer rows': {...nested, reply: ['c', 'a', 'b'], replied: 'c1,c2,a1,a2,b1,b2'},
      'nested rows without a wrapper': {...nested, replied: 'c1,c2,x1,x2'},
      'a list in a condition in a row': {
        rows: '["a", "b"]', order: 'a,a1,a2,b,b1,b2',
        row: `${field}\n        if name != "":\n          for part in ["1", "2"] key=part:\n            input aria-label=part testId=\`\${name}\${part}\``,
      },
      'three lists with repeated outer keys and indexed inner rows': {
        rows: '["a", "a"]', order: 'a10,a11,a20,a21,a10,a11,a20,a21',
        row: 'for part in ["1", "2"] key=part:\n          for mark, i in ["!", "!"] key=i:\n            input aria-label=mark testId=`${name}${part}${i}`',
      },
      'a list in a match in a row': {
        rows: '["a", "b", "c"]', order: 'a1,a2,b3,c3',
        row: `match (name == "a" ? some(name) : none):
          some(got):
            for part in ["1", "2"] key=part:
              input aria-label=part testId=\`\${got}\${part}\`
          none:
            for part in ["3"] key=part:
              input aria-label=part testId=\`\${name}\${part}\``,
      },
      'inlined component': {rows: names, row: 'Item(label=name)', order: 'a,b,c'},
      Markdown: {rows: names, row: `column:\n          ${field}\n          text "*one* two" markup="markdown"`, order: 'a,b,c'},
    };
    for (const [name, {rows, row = field, order, reply = ['c', 'x'], replied = order}] of Object.entries(cases)) {
      const source = `source names() -> string[]:
  url "https://feed.example/names"

component App:
  state items = ${names}
  resource reply = names() as shape string[] else empty()
  view:
    column:
      for name in ${rows} key=name:
        ${row}
      text (pending(reply) ? "waiting" : "replied") testId="status"

${item}`;
      await page(mode, source, async p => {
        const typed = order.split(',').map((_, index) => `typed${index}`).join();
        const kept = [`${order},status`, typed, 0, 0];
        // A development page builds its rows again, so only their number and order are fixed there.
        const seen = mode === 'release' ? kept : [kept[0], expect.any(String), expect.any(Number), 0];
        expect(await read(p), name).toEqual(seen);
        await p.evaluate(`answer(${JSON.stringify(reply)})`);
        await fixtureReady(p, name, "document.querySelector('[data-testid=status]').textContent === 'replied'");
        if (replied === order) expect(await read(p), name).toEqual(seen);
        else {
          const before = mode === 'release' ? order.split(',') : [];
          const values = replied.split(',').map(id => before.includes(id) ? `typed${before.indexOf(id)}` : '').join();
          expect((await read(p)).slice(0, 2), name).toEqual([`${replied},status`, values]);
        }
      }, {seed});
    }
  }, 60000);

  test(`${mode} nested rows in a component keep their fields on a page with routes`, async () => {
    const source = `routes nav:
  home "/" render=build
  entry "/entries/:id" render=request

component App:
  state flip = false
  action change:
    flip = !flip
  view:
    column:
      if top(nav).name == "home":
        for name in (flip ? ["c", "a", "b"] : ["a", "b", "c"]) key=name:
          Pair(label=name)
        Pair(label="z")
      else:
        text "Entry"
      button "Change" press=change
      link "Next" href=path("entry", "next")

component Pair(label: string):
  view:
    for part in ["1", "2"] key=part:
      input aria-label=part testId=\`\${label}\${part}\`
`;
    await page(mode, source, async p => {
      const fields = () => p.evaluate(`[...document.querySelectorAll('input')].map(node => [node.dataset.testid, node.value].join('=')).join()`);
      await p.evaluate(`document.querySelectorAll('input').forEach(node => node.value = node.dataset.testid)`);
      await p.evaluate(`document.querySelector('button').click()`);
      await fixtureReady(p, 'reordered rows', "document.querySelector('input').dataset.testid === 'c1'");
      expect(await fields()).toBe('c1=c1,c2=c2,a1=a1,a2=a2,b1=b1,b2=b2,z1=z1,z2=z2');
    });
  }, 60000);

  if (mode === 'release') test('a flat list keeps the fields of a shared component', async () => {
    const source = `component App:
  view:
    column:
      list virtualized=false listStyle="none":
        for name in ["a", "b"] key=name:
          text name
      for name in ["x", "y"] key=name:
        Item(label=name)
      Item(label="end")

${item}`;
    await page(mode, source, async p => {
      expect(await read(p)).toEqual(['x,y,end', 'typed0,typed1,typed2', 0, 0]);
    }, {seed});
  });
}
