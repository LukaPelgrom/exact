import { expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { once } from './differential.mjs';

export async function duoGuest(build, visit, dev) {
  const duo = join(import.meta.dir, '../../../apps/duo-lab');
  const {app, name, packages, data, hatches} = JSON.parse(readFileSync(join(duo, 'app.json'), 'utf8'));
  const inputs = {'app.json':JSON.stringify({app, name, packages, data, hatches, web_routes:{client_shell:true}})};
  for (const path of ['native-views.contract', 'safe-areas.contract',
    'modules/guide-list/module.contract', 'modules/guide-list/web/index.mjs']) {
    inputs[path] = readFileSync(join(duo, path));
  }
  const route = 'native-views.contract';
  inputs[route] = once(inputs[route].toString(), 'navigationKey=routeKey',
    'navigationKey=routeKey navigationPresentation="modal" navigationDetent="large"');
  const source = `use NativeViews from "./native-views.contract"
routes nav:
  home "/"
  note "/note"
component App:
  action follow(url: string):
    nav = go(nav, url)
  action show:
    nav = push(nav, "/note")
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      for entry in stack(nav) key=entry.id:
        if entry.name == "home":
          column navigationKey=entry.id.toString():
            button "Show" press=show
        if entry.name == "note":
          NativeViews(routeKey=entry.id.toString())
`;
  const {result,out} = build(`duo-guest-${dev}`,source,dev,inputs);
  expect(result.exitCode,result.stdout.toString()).toBe(0);
  await visit(readFileSync(join(out,'index.html'),'utf8'), async (page,url) => {
    const cdp = await page.context().newCDPSession(page);
    await page.setViewportSize({width:951,height:800});
    await page.goto(url.href);
    await page.getByRole('button',{name:'Show'}).click();
    const note = page.getByLabel('Note', {exact:true});
    await note.fill('Keep this draft');
    const guest = page.frameLocator('iframe[title="Embedded safe area"]');
    const documentStart = () => guest.locator('output').evaluate(() => performance.timeOrigin);
    const origin = await documentStart();
    for (const [width,right,bottom,left,padding] of [
      [951,84,34,0,12], [951,0,34,84,12], [375,0,34,0,46], [375,0,0,0,12],
      [375,0,34,0,46], [951,0,34,0,12],
    ]) {
      await page.setViewportSize({width,height:800});
      await cdp.send('Emulation.setSafeAreaInsetsOverride',{insets:{top:11,right,bottom,left}});
      const text = `top 11 · right ${right} · bottom ${bottom} · left ${left}`;
      await guest.getByText(text,{exact:true}).waitFor();
      expect(await documentStart()).toBe(origin);
      const edges = await guest.locator('body').evaluate(body => {
        const style = getComputedStyle(body);
        return [style.paddingTop,style.paddingRight,style.paddingBottom,style.paddingLeft].map(parseFloat);
      });
      expect(edges).toEqual([11,right,bottom,left]);
      expect(await note.evaluate(el => getComputedStyle(el).paddingBottom)).toBe(padding+'px');
      expect(await note.inputValue()).toBe('Keep this draft');
    }
    await page.keyboard.press('Escape');
    await page.locator('iframe').waitFor({state:'detached'});
  }, path => path.endsWith('.mjs') || path.startsWith('/assets/')
    ? new Response(Bun.file(join(out,path))) : undefined);
}
