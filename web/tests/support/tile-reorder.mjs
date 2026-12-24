import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

export function registerTileReorder(build, visit, cli) {
  for (const dev of [false, true]) {
    test(`mounted tiles preview row crossings and drop by key (dev=${dev})`, async () => {
      const layout = dev ? 'virtualized=false display="grid" grid-template-columns="100px 100px 100px"' :
        'display="flex" flex-direction="row" flex-wrap="wrap"';
      const source = `component App:
  state tiles = ["a", "b", "c", "d", "e"${dev ? '' : ', "f"'}]
  state drops = ""
  action move(item: string, before: string?):
    let rest = tiles.filter(k => k != item)
    let i = match before { case some(b) => rest.indexOf(b), case none => rest.length }
    tiles = rest.slice(0, i).concat([item]).concat(rest.slice(i, rest.length))
    drops = drops + item + "/" + (match before { case some(b) => b, case none => "end" }) + ","
  view:
    column:
      list id="tiles" width=316 ${layout} gap=8 reorderdrop=move:
        for tile in tiles key=tile:
          column width=100 height=100 testId=tile:
            button "Move" reorderFor="tiles" touch-action="none" aria-label=tile
      text drops testId="drops"
`;
      const {result,out} = build(`tile-order-${dev}`,source,dev);
      expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
      if (!dev) {
        const embed = join(out,'..','embed');
        const built = Bun.spawnSync([cli,'--static-web','build',join(out,'..'),'--embed','--out',embed]);
        expect(built.exitCode, built.stdout.toString()).toBe(0);
        const host = '<div id="host"></div><script type="module">import {mount} from "/index.js"; mount(document.getElementById("host"))</script>';
        await visit(host, async (page,url) => {
          await page.goto(url.href);
          await page.locator('#tiles').evaluate(el=>Object.assign(el.style,{height:'128px',overflow:'auto'}));
          await page.getByTestId('b').locator('[tabindex="0"]').hover();
          await page.mouse.down();
          await page.mouse.move(130,56);
          await page.mouse.wheel(0,80);
          await page.waitForFunction(el=>el.getBoundingClientRect().y<0, await page.getByTestId('d').elementHandle(), {timeout:3000});
          await page.mouse.up();
        }, path=>path!=='/' ? new Response(Bun.file(join(embed,path))) : undefined);
      }
      await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
        await page.goto(url.href);
        const tile = name => page.getByTestId(name);
        const grip = tile('b').getByRole('button');
        await tile('b').locator('[data-reorderfor][tabindex="0"]').waitFor();
        const origin = await tile('b').boundingBox();
        const at = (name, dx, dy) => page.waitForFunction(({name,x,y}) => {
          const box = document.querySelector('[data-testid="'+name+'"]').getBoundingClientRect();
          return Math.abs(box.x-x)<0.5 && Math.abs(box.y-y)<0.5;
        }, {name,x:origin.x+dx,y:origin.y+dy}, {timeout:3000});
        const start = await grip.boundingBox();
        const move = (dx,dy) => page.mouse.move(start.x+5+dx,start.y+5+dy);
        await move(0,0);
        await page.mouse.down();
        await move(108,0);
        await at('c',0,0);
        await page.keyboard.press('Escape');
        await page.mouse.up();
        await at('c',108,0);
        expect(await tile('drops').textContent()).toBe('');
        await move(0,0);
        await page.mouse.down();
        await move(108,0);
        await at('c',0,0);
        await move(48,0);
        await at('c',108,0);
        await page.mouse.up();
        expect(await tile('drops').textContent()).toBe('');
        await move(0,0);
        await page.mouse.down();
        await move(-108,108);
        await at('d',108,0);
        await at('c',0,0);
        await at('e',0,108);
        expect(await tile('drops').textContent()).toBe('');
        await page.mouse.up();
        await at('b',-108,108);
        expect(await tile('drops').textContent()).toBe('b/e,');
        await grip.press('Space');
        await page.keyboard.press('ArrowUp');
        await at('b',-108,0);
        await page.keyboard.press('ArrowDown');
        await page.keyboard.press('ArrowRight');
        if (!dev) await page.keyboard.press('ArrowRight');
        await at('b',dev ? 0 : 108,108);
        await page.keyboard.press('Enter');
        expect(await tile('drops').textContent()).toBe('b/e,b/end,');
        // The release can be the first contact reported over the final slot.
        await page.emulateMedia({reducedMotion:'reduce'});
        const input = await page.context().newCDPSession(page);
        const mouse = (type,dx,dy) => input.send('Input.dispatchMouseEvent',{
          type, button:'left', buttons:type==='mouseReleased'?0:1, clickCount:1,
          x:start.x+5+dx, y:start.y+5+dy,
        });
        await mouse('mousePressed',dev ? 0 : 108,108);
        await mouse('mouseMoved',-108,108);
        await at('b',-108,108);
        await mouse('mouseReleased',-108,0);
        await at('b',-108,0);
        expect(await tile('drops').textContent()).toBe('b/e,b/end,b/a,');

        // A fast drag may cross slop only on release.
        await mouse('mousePressed',-108,0);
        await mouse('mouseReleased',-101,0);
        expect(await tile('drops').textContent()).toBe('b/e,b/end,b/a,');
        await mouse('mousePressed',-108,0);
        await mouse('mouseReleased',0,0);
        expect(await tile('drops').textContent()).toBe('b/e,b/end,b/a,b/c,');
        // At 125% zoom a 126px viewport rounds to 158px, leaving 102px to scroll.
        const rail = await page.addStyleTag({content:`#tiles{height:${dev ? 126 : 128}px;overflow:auto;zoom:1.25}`});
        await mouse('mousePressed',27,0);
        await mouse('mouseMoved',27,140);
        await at('d',162,dev ? -102 : -100);
        await at('b',27,140);
        // Once the last scroll event has landed, holding the edge needs no new boxes.
        expect(await tile('b').evaluate(async el => {
          await new Promise(requestAnimationFrame);
          let reads = 0;
          el.getBoundingClientRect = () => {
            reads++;
            return Element.prototype.getBoundingClientRect.call(el);
          };
          await new Promise(requestAnimationFrame);
          delete el.getBoundingClientRect;
          return reads;
        })).toBe(0);
        await page.keyboard.press('Escape');
        await mouse('mouseReleased',27,140);
        await rail.evaluate(node=>node.remove());

        await page.addStyleTag({content:'body{min-height:200vh}'});
        await mouse('mousePressed',0,0);
        await mouse('mouseMoved',0,32);
        await page.evaluate(() => scrollBy(0,80));
        await at('b',0,32);
        await at('d',108,-80);
        await page.keyboard.press('Escape');
        await mouse('mouseReleased',0,32);
        await page.evaluate(() => scrollTo(0,0));

        // Distributing one spare pixel makes the centre tile slightly wider.
        await page.addStyleTag({content:`
          #tiles{width:317px}
          #tiles > *{flex-grow:1}
          [data-testid=b]{margin-top:.1px}
        `});
        await grip.press('Space');
        await page.keyboard.press('ArrowRight');
        await page.keyboard.press('Enter');
        expect(await tile('drops').textContent()).toEndWith('b/d,');
        await mouse('mousePressed',108,0);
        await mouse('mouseMoved',0,0);
        await mouse('mouseReleased',0,0);
        expect(await tile('drops').textContent()).toEndWith('b/d,b/c,');
      }, path => ['/motion.wasm','/exact-motion.mjs'].includes(path) ? new Response(Bun.file(join(out,path))) : undefined);
    });
  }
}
