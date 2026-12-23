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
      'nested rows without a wrapper': {
        rows: '["a", "b"]', order: 'a1,a2,b1,b2',
        row: 'for part in ["1", "2"] key=part:\n          input aria-label=part testId=`${name}${part}`',
      },
      'inlined component': {rows: names, row: 'Item(label=name)', order: 'a,b,c'},
      Markdown: {rows: names, row: `column:\n          ${field}\n          text "*one* two" markup="markdown"`, order: 'a,b,c'},
    };
    for (const [name, {rows, row = field, order, replied = order}] of Object.entries(cases)) {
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
        await p.evaluate('answer(["c", "x"])');
        await fixtureReady(p, name, "document.querySelector('[data-testid=status]').textContent === 'replied'");
        if (replied === order) expect(await read(p), name).toEqual(seen);
        else expect((await read(p)).slice(0, 2), name).toEqual([`${replied},status`, mode === 'release' ? 'typed2,' : ',']);
      }, {seed});
    }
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
