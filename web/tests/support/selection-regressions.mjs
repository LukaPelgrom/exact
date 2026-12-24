import {fixtureReady} from './browser.mjs';
import {expect, test} from 'bun:test';

async function fullscreenChange(p, action) {
  await p.evaluate(`window.changed = new Promise(done => document.addEventListener(
    'fullscreenchange', () => done(), {capture:true, once:true})); void 0`);
  await action();
  await p.evaluate('changed');
}

export function registerSelectionRegressions({mode, app, column, page, publish, key, activeTestId, read, readLog, press, patch}) {
  async function enterFromPage(p, selector) {
    await p.evaluate(`document.querySelector('${selector}').addEventListener('click',
      e => e.currentTarget.requestFullscreen(), {once:true})`);
    await fullscreenChange(p, () => press(p, selector));
  }

  test(`${mode} full screen follows the requested element and browser exit`, async () => {
    const source = target => `component App:
  state full = false
  action changed(active: bool):
    full = active
  action toggle(id: string):
    if full:
      exitFullscreen()
    else:
      requestFullscreen(id)
  view:
    column id="player"${target === 'player' ? ' fullscreenchange=changed' : ''}:
      video id="clip" src="/clip.webm" width=160 height=90${target === 'clip' ? ' fullscreenchange=changed' : ''}
      button (full ? "Exit" : "Enter") id="toggle" press=toggle("player")
      button "Video" id="video" press=toggle("clip")
`;
    const media = {onRequest: path => path === '/clip.webm' ? new Response(null, {status:204}) : null};
    async function change(p, action, id, label) {
      await fullscreenChange(p, action);
      expect(await p.evaluate('[document.fullscreenElement?.id ?? null, document.getElementById("toggle").textContent]'))
        .toEqual([id, label]);
    }
    await page(mode, source('player'), async p => {
      // A scripted click has no user activation. A real press must still work afterwards.
      expect(await p.evaluate(`new Promise(done => {
        addEventListener('unhandledrejection', e => pageErrors.push(String(e.reason)));
        const button = document.getElementById('toggle');
        document.addEventListener('fullscreenerror', () => done([document.fullscreenElement, button.textContent]), {once:true});
        button.click();
      })`)).toEqual([null, 'Enter']);
      const toggle = () => press(p, '#toggle');
      await change(p, toggle, 'player', 'Exit');
      await change(p, toggle, null, 'Enter');
      await change(p, () => press(p, '#video'), 'clip', 'Enter');
      await change(p, () => p.evaluate('document.exitFullscreen()'), null, 'Enter');
    }, media);
    await page(mode, source('clip'), async p => {
      await change(p, () => press(p, '#video'), 'clip', 'Exit');
      await change(p, () => p.evaluate('document.exitFullscreen()'), null, 'Enter');
    }, media);
  });

  test(`${mode} full screen changes reach a container without media or commands`, async () => {
    const product = await publish(mode, `component App:
  state full = false
  action changed(active: bool):
    full = active
  view:
    column id="player" fullscreenchange=changed:
      text (full ? "Full screen" : "In page") id="status"
`);
    expect(product.html).not.toMatch(/requestFullscreenById|leaveFullscreen/);
    await page(mode, product, async p => {
      const label = () => p.evaluate('document.getElementById("status").textContent');
      await enterFromPage(p, '#player');
      expect(await label()).toBe('Full screen');
      await fullscreenChange(p, () => p.evaluate('document.exitFullscreen()'));
      expect(await label()).toBe('In page');
    });
  });

  test(`${mode} full screen requests select their row once and another mount cannot exit`, async () => {
    const list = await publish(mode, `component App:
  action enter:
    requestFullscreen("player")
  view:
    column:
      for item in ["a", "b"] key=item:
        column id="player" testId=item:
          button "Enter" press=enter
`, undefined, {fragment:'list'});
    const other = await publish(mode, `component App:
  action leave:
    exitFullscreen()
  view:
    button "Exit" press=leave
`, undefined, {fragment:'other'});
    expect(list.html).not.toContain('leaveFullscreen');
    expect(other.html).not.toMatch(/requestFullscreenById|focusById/);
    const html = `<!doctype html><div id="list">${list.html}</div><div id="other">${other.html}</div>`;
    await page(mode, {html}, async p => {
      await p.evaluate(`{
        window.calls = [];
        const request = Element.prototype.requestFullscreen;
        Element.prototype.requestFullscreen = function() {
          calls.push(this.dataset.testid);
          return request.call(this);
        };
        const exit = document.exitFullscreen.bind(document);
        document.exitFullscreen = () => { calls.push('exit'); return exit(); };
      }`);
      const enter = () => press(p, '[data-testid=b] button');
      await fullscreenChange(p, async () => {
        await enter();
        expect(await p.evaluate('calls')).toEqual(['b']);
      });
      await enter();
      await p.evaluate('document.querySelector("#other button").click()');
      expect(await p.evaluate('[calls, document.fullscreenElement?.dataset.testid]')).toEqual([['b'], 'b']);
      await fullscreenChange(p, () => p.evaluate('document.exitFullscreen()'));
      await enterFromPage(p, '#other button');
      await fullscreenChange(p, () => press(p, '#other button'));
      expect(await p.evaluate('document.fullscreenElement')).toBeNull();
    });
  });

  const editor = binding => app + `  state shown = true
  state events = ""
  state draft = ""
  action edit(value: string):
    draft = value
  action hide:
    shown = false
  action leave:
    events = events + "blur"
  action exit:
    events = events + " out"
${column}      head title=(shown ? "Edit  draft" : "Saved") description=(shown ? "Editing" : "Done")
      button "Hide" press=hide
      if shown:
        input aria-label="Draft" blur=leave focusout=exit${binding}
      text draft testId="draft"
` + readLog;
  const bound = ' value=draft input=edit';
  for (const binding of ['', bound]) {
    test(`${mode} removing a focused ${binding ? 'bound' : 'plain'} input delivers blur once after the patch`, async () => {
      await page(mode, editor(binding), async p => {
        const result = await p.evaluate(`(async () => {
          const field = document.querySelector('input');
          const log = document.querySelector('[data-testid=events]');
          field.focus();
          const work = document.body.turnWork, start = work?.turns;
          document.querySelector('button').click();
          const sync = [field.isConnected, log.textContent];
          await Promise.resolve();
          return [sync, log.textContent, document.title, document.querySelector('meta[name=description]').content,
            work ? work.turns - start : null];
        })()`);
        expect(result).toEqual([[false, ''], 'blur out', 'Saved', 'Done', mode === 'development' ? 3 : null]);
      });
    });
  }

  test(`${mode} typing leaves unchanged document metadata alone`, async () => {
    await page(mode, editor(bound), async p => {
      await p.evaluate(`{
        document.querySelector('input').focus();
        window.writes = [];
        new MutationObserver(records => writes.push(...records.map(r => r.target.nodeName)))
          .observe(document.head, {subtree:true, childList:true, attributes:true, characterData:true});
      }`);
      await p.send('Input.insertText', {text:'a'});
      await p.send('Input.insertText', {text:'b'});
      expect(await p.evaluate("document.querySelector('[data-testid=draft]').textContent")).toBe('ab');
      expect(await p.evaluate('writes')).toEqual([]);
    });
  });

  test(`${mode} calendar edits update a live heading and keep the field's bounds`, async () => {
    const source = `component App:
  state day = "2026-01-01"
  action edited(value: string):
    day = value
  view:
    column:
      input type="date" aria-label="Date" min="2026-01-01" value=day id="field" change=edited
      text day role="heading" aria-level=(day == "2026-01-01" ? 2 : 3) id="title"
`;
    await page(mode, source, async p => {
      expect(await p.evaluate('[field.type,field.min,field.value]')).toEqual(['date','2026-01-01','2026-01-01']);
      await p.evaluate("field.value='2026-02-04';field.dispatchEvent(new Event('change',{bubbles:true}))");
      expect(await p.evaluate("[title.textContent,title.getAttribute('aria-level')]")).toEqual(['2026-02-04','3']);
    });
  });

  test(`${mode} scrollend sees the final coalesced position`, async () => {
    const source = `component App:
  state offset = 0
  state last = 0
  action moved(x: number, y: number):
    offset = y
  action finished:
    last = offset
  action move:
    scrollBy("pane", 0, 75)
  view:
    column:
      button "Move" press=move id="go"
      scroll id="pane" height=100 scroll=moved scrollend=finished:
        box height=500 flex-shrink=0
      text last id="result"
`;
    await page(mode, source, async p => {
      await press(p, '#go');
      await fixtureReady(p, 'scrollend', "result.textContent==='75'");
    });
  }, 30000);

  test(`${mode} keyed reveal mounts a distant row before focusing it`, async () => {
    const source = `component App:
  state count = 120
  state started = false
  action start:
    started = true
  action move:
    scrollIntoView("pane", 80, block="start", offset=3, behavior="instant")
    focus("item80")
  task reveal when started key=started:
    after(5, move)
  view:
    column:
      button "Move" press=start id="go"
      list id="pane" virtualized=true estimated-item-height=24 listStyle="none" display="block" height=120 overflow-y="auto":
        for item in range(count) key=item:
          button "Item" height=24 id=("item" + item.toString())
`;
    await page(mode, source, async p => {
      await press(p, '#go');
      await fixtureReady(p,'reveal','document.activeElement.id==="item80"');
      expect(await p.evaluate('pane.scrollTop')).toBeGreaterThan(1800);
    });
  }, 30000);

  test(`${mode} selection geometry leaves the field alone until its range command commits`, async () => {
    const source = `component App:
  state width = 0
  action selectPart:
    width = rangeFrame("entry", 1, 4).width
    setSelectionRange("entry", 1, 4, "backward")
  view:
    column:
      textarea id="entry" aria-label="Text" value="abcdef"
      button "Select" id="choose" press=selectPart
      text width id="result"
`;
    await page(mode, source, async p => {
      await press(p, '#choose');
      expect(await p.evaluate("Number(result.textContent)")).toBeGreaterThan(0);
      expect(await p.evaluate("[entry.selectionStart,entry.selectionEnd,entry.selectionDirection]")).toEqual([1,4,'backward']);
    });
  }, 30000);

  test(`${mode} a routed editor keeps the next key when its hint disappears`, async () => {
    // Plain and persisted drafts use different control writers.
    for (const storage of ['', ' persist']) {
      const source = `routes nav:
  home "/" render=build
component App:
  state draft = ""${storage}
  action edit(value: string):
    draft = value
  view:
    column:
      if draft == "":
        text "Add a reading" id="hint"
      textarea id="entry" value=draft input=edit aria-label="Gauge"
      text draft id="echo"
`;
      await page(mode, source, async p => {
        expect(await p.evaluate('entry.previousElementSibling?.id')).toBe('hint');
        await press(p, '#entry');
        await key(p, '5', 'Digit5', 53);
        await key(p, '2', 'Digit2', 50);
        expect(await p.evaluate(`[document.activeElement === entry, entry.selectionStart, entry.selectionEnd,
          entry.value, echo.textContent, document.getElementById('hint')]`)).toEqual([true, 2, 2, '52', '52', null]);
      });
    }
  });

  for (const tag of ['input', 'textarea']) {
    test(`${mode} ${tag} settles a rewrite when composition ends without compositionend`, async () => {
      const source = app + `  state draft = "ab"
  state events = ""
  action edit(v: string):
    draft = v
    events = events + "edit;"
  action rewrite:
    draft = "XY"
${column}      ${tag} id="entry" value=draft input=edit aria-label="Draft"
      button "Rewrite" testId="rewrite" press=rewrite retainFocus=true
      text draft testId="draft"
` + readLog;

      for (const end of ['blur', 'input']) {
        const missing = end === 'blur'
          ? "if(!document.hidden)finish({type:'compositionend',stopPropagation(){}});"
          : 'if(n.composing&&!e.isComposing)return finish(e);';
        for (const seeded of [false, true]) await page(mode, source, async p => {
          await key(p, 'Tab', 'Tab', 9);
          await key(p, 'Home', 'Home', 36);
          await key(p, 'ArrowRight', 'ArrowRight', 39);
          // Interrupt delivery of the browser's compositionend to the editor.
          await p.evaluate("addEventListener('compositionend', e => e.stopPropagation(), {capture:true, once:true})");
          await p.send('Input.imeSetComposition', {text:'日', selectionStart:1, selectionEnd:1});
          await press(p, '[data-testid=rewrite]');
          expect(await read(p)).toMatchObject({active:'entry', value:'a日b', draft:'XY', events:'edit;'});
          if (end === 'blur') {
            await key(p, 'Tab', 'Tab', 9);
          } else {
            await p.send('Input.insertText', {text:'日'});
            await p.evaluate("document.getElementById('entry').dispatchEvent(new InputEvent('input', {bubbles:true}))");
          }
          expect(await read(p), end).toMatchObject({value:seeded ? 'a日b' : 'XY', draft:'XY', events:'edit;'});
          if (seeded) return;
          await p.evaluate("document.getElementById('entry').dispatchEvent(new CompositionEvent('compositionend', {bubbles:true}))");
          if (end === 'blur') await key(p, 'Tab', 'Tab', 9, 8);
          await key(p, 'End', 'End', 35);
          await key(p, 'z', 'KeyZ', 90);
          expect(await read(p)).toMatchObject({value:'XYz', draft:'XYz', events:'edit;edit;'});
        }, {seed:seeded ? patch(missing, '') : undefined});
      }
    }, 20000);
  }

  test(`${mode} selectText replaces only the calling row's text`, async () => {
    const source = app + `  action activate:
    selectText("entry")
${column}      for item in ["one", "two"] key=item:
        input id="entry" testId=\`field-\${item}\` focus=activate value="time" aria-label="Entry"
`;
    for (const seeded of [false,true]) await page(mode, source, async p => {
      await key(p, 'Tab', 'Tab', 9);
      await key(p, 'Tab', 'Tab', 9);
      expect(await activeTestId(p)).toBe('field-two');
      await key(p, '3', 'Digit3', 51);
      expect(await p.evaluate('Array.from(document.querySelectorAll("input"), n=>n.value)')).toEqual(['time', seeded ? 'time3' : '3']);
    }, {seed:seeded ? patch('node.select?.();', 'node.setSelectionRange(node.value.length,node.value.length);') : undefined});
  });

  test(`${mode} selectText selects once on focus and ignores a removed target`, async () => {
    for (const field of ['type="text"', 'type="number"', 'inputmode="decimal"']) {
      const source = app + `  state events = ""
  action activate:
    selectText("entry")
  action tick:
    events = "tick"
  action remove:
    events = "removed"
    selectText("entry")
${column}      if events != "removed":
        input id="entry" focus=activate ${field} value="1.25" aria-label="Time"
      button "Tick" press=tick retainFocus=true testId="tick"
      button "Remove" press=remove testId="remove"
` + readLog;
      await page(mode, source, async p => {
        await key(p, 'Tab', 'Tab', 9);
        await key(p, '3', 'Digit3', 51);
        expect(await read(p)).toMatchObject({active:'entry', value:'3'});
        await press(p, '#entry');
        await press(p, '[data-testid=tick]');
        await key(p, '4', 'Digit4', 52);
        expect(await read(p)).toMatchObject({active:'entry', value:'34', events:'tick'});
        await press(p, '[data-testid=remove]');
        expect((await read(p)).tag).toBeNull();
      });
    }
  }, 20000);

  test(`${mode} a reply removing a loading message preserves the selected text below it`, async () => {
    const source = `source answer() -> number:
  url "https://focus.example/answer"
component App:
  resource value = answer() as shape number else empty()
  view:
    column:
      if pending(value):
        text "Loading" testId="loading"
      input aria-label="Draft"
      text \`\${value}\` testId="result"
`;
    const seed = patch('<head>', `<head><script>
      window.fetch = () => new Promise(resolve => window.reply = () => resolve(Response.json(7)));
    </script>`);
    await page(mode, source, async p => {
      await fixtureReady(p, 'pending reply', 'window.reply && document.querySelector("[data-testid=loading]") !== null');
      await p.evaluate("window.draft = document.querySelector('input'); draft.focus()");
      await p.send('Input.insertText', {text:'abcd'});
      await p.evaluate("draft.setSelectionRange(1, 3, 'backward'); reply()");
      await fixtureReady(p, 'accepted reply', "document.querySelector('[data-testid=result]').textContent === '7'");
      expect(await p.evaluate(`[document.querySelector('[data-testid=loading]'), document.activeElement === draft,
        draft.selectionStart, draft.selectionEnd, draft.selectionDirection]`)).toEqual([null, true, 1, 3, 'backward']);
      await key(p, 'x', 'KeyX', 88);
      expect(await p.evaluate('draft.value')).toBe('axd');
    }, {seed});
  });

  test(`${mode} a focused row keeps focus when the rows around it move or leave`, async () => {
    const viewport = '  resource viewport = exactViewport() as shape Window\n';
    const field = item => `input keydown=pressed aria-label=${item} testId=${item}`;
    const cases = {
      reorder: {row: field('item')},
      bound: {row: 'input value=draft input=write keydown=pressed aria-label=item testId=item'},
      viewport: {row: field('item'), resource: viewport},
      'nested ranges': {row: `for part in [item] key=part:\n          ${field('part')}`, resource: viewport},
      route: {
        row: field('item'), routes: 'routes nav:\n  home "/"\n  notfound render=build\n',
        items: 'derive items = searchParam(top(nav), "order") == "ba" ? ["b", "a"] : ["a", "b"]',
        change: 'nav = replace(nav, (n % 2 == 0 ? "/?order=ba" : "/"))',
      },
      'many rows': {row: field('item'), after: 'for line in range(60) key=line:\n        text `${line}`'},
      push: {
        row: field('item'), routes: 'routes nav:\n  home "/" render=build\n  other "/other" render=build\n  notfound render=build\n',
        items: 'derive items = top(nav).name == "other" ? ["b", "a"] : ["a", "b"]',
        change: 'nav = push(nav, (n % 2 == 0 ? "/other" : "/"))',
      },
      removal: {row: field('item'), change: 'items = ["b"]', fields: ['b']},
      'removal above': {row: 'text item', change: 'items = ["b"]', fields: ['after'], after: field('"after"')},
      'key change above': {row: 'text item', loop: '["a"] key=`${item}${n}`', fields: ['after'], after: field('"after"')},
    };
    for (const [name, {
      row, resource = '', routes = '', items = 'state items = ["a", "b"]', loop = 'items key=item',
      change = 'items = (n % 2 == 0 ? ["b", "a"] : ["a", "b"])', fields = ['a', 'b'], after,
    }] of Object.entries(cases)) {
      const source = `${routes}${resource && 'type Window = {\n  width: number,\n}\n'}component App:
  ${items}
  state n = 0
  state draft = ""
${resource}  action write(value: string):
    draft = value
  action pressed(key: string):
    ${change}
    n = n + 1
  view:
    column:
      for item in ${loop}:
        ${row}
${after ? `      ${after}\n` : ''}      text \`\${n}\` testId="n"
${resource && '      text `${viewport.width}`\n'}`;
      for (const id of fields) await page(mode, source, async p => {
        await p.evaluate(`document.querySelector('[data-testid=${id}]').focus()`);
        for (const [index, letter] of ['x', 'y', 'z'].entries()) {
          await key(p, letter, `Key${letter.toUpperCase()}`, letter.toUpperCase().charCodeAt());
          expect(await p.evaluate(`(() => {
            const field = document.activeElement;
            return [field.dataset.testid, field.value, field.selectionStart, document.querySelector('[data-testid=n]').textContent,
              [...document.querySelectorAll('[data-testid]')].map(node => node.dataset.testid).join()];
          })()`), `${name} ${id}`).toEqual([id, 'xyz'.slice(0, index + 1), index + 1, String(index + 1),
            fields.length === 1 ? `${id},n` : index % 2 ? 'a,b,n' : 'b,a,n']);
        }
      });
    }
  }, 60000);
}
