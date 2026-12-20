import {expect, test} from 'bun:test';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {inlineDevelopment} from './support/route-scripts.mjs';

const captureStamp = 'state={scope:routeScope,router:published,...old,...fields}';
function withoutCaptureStamp(html) {
  expect(html.split(captureStamp)).toHaveLength(2);
  return html.replace(captureStamp, 'state={...old,...fields}');
}

const entry = page => page.evaluate('({key:navigation.currentEntry.key,state:navigation.currentEntry.getState()??null})');
async function capturedRoute(page, key, scope) {
  const record = await page.evaluate(key=>navigation.entries().find(row=>row.key===key).getState(),key);
  expect(record?.scope, 'the departure capture writes the session scope').toBe(scope);
  return record;
}
async function stageEarlier(page, output, mode, writer) {
  const first = await entry(page);
  if (!writer) return first;
  const site = join(output(), writer, mode);
  const html = inlineDevelopment(site, readFileSync(join(site, 'index.html'), 'utf8'));
  const fingerprints = [...html.matchAll(/const scopeKey="([0-9a-f]{16})";/g)];
  expect(fingerprints).toHaveLength(1);
  const stack = [[80,'catalogue','/','catalogue',[],'']];
  first.state = {
    scope:fingerprints[0][1]+crypto.randomUUID(),
    router:{tab:'catalogue',tabs:[['catalogue',stack]],stack,next:81},
    focus:['n1[[1,"EarlierRow"]]', 'n2'],
    scroll:{visit:80,window:[0,0],nodes:[[['n1[[1,"EarlierRow"]]', 'n3'],19,0,null]]},
    kept:{0:['EarlierRow']}, visitState:['EarlierRow'],
  };
  await page.evaluate(state=>navigation.updateCurrentEntry({state}),first.state);
  return first;
}

export function firstCaptureTests({engine, mode, gap, beginNavigation, resume, isLive, liveWithin, output}) {
  const read = id => `document.querySelector('[data-testid="${id}"]:not([inert] *)')`;
  test(`${engine} ${mode} native fragment entry inherits the origin record`, () =>
    gap({variant:'first-capture-kept', holdReply:true}, async ({page}) => {
      await resume(page);
      expect(await liveWithin(page)).toBe(true);
      await page.getByTestId('keep').evaluate(node=>node.click());
      const anchor = page.getByTestId('away');
      await anchor.evaluate(node=>{node.href='#target';});
      const origin = await entry(page);
      expect(origin.state.scope).toBeString();
      expect(origin.state.kept[origin.state.router.stack.at(-1)[0]]).toEqual([1]);
      await anchor.click({noWaitAfter:true});
      await page.waitForURL(url=>url.hash==='#target');
      const fragment = await entry(page);
      expect(fragment.key).not.toBe(origin.key);
      expect(await page.evaluate('navigation.currentEntry.sameDocument')).toBe(true);
      expect(fragment.state?.scope, 'the fragment entry carries the full origin scope').toBe(origin.state.scope);
      expect(fragment.state.router, 'the fragment entry carries the origin router').toEqual(origin.state.router);
      expect(fragment.state.kept, 'the fragment entry carries the origin kept rows').toEqual(origin.state.kept);
    }), 30000);
  if (engine !== 'firefox') return;
  const abandonDeparture = async (page, answer) => {
    const abandoned = page.waitForResponse(response=>new URL(response.url()).pathname==='/other' && response.status()===204);
    answer(204);
    await abandoned;
  };
  const abandon = async (context, first) => {
    const {page} = context;
    const {answer} = await beginNavigation(context);
    expect(await page.evaluate(isLive), 'the departure holds adoption at first').toBe(false);
    await resume(page);
    expect(await liveWithin(page), 'the view publishes while the departure is held').toBe(true);
    expect(await page.evaluate('startup.signal.aborted')).toBe(false);
    expect(await entry(page), 'the held startup leaves the entry untouched').toEqual(first);
    await abandonDeparture(page, answer);
    expect(await entry(page), 'abandoning the departure leaves the entry untouched').toEqual(first);
  };
  const keptDefault = 'state.kept??=keptCopy();';
  const replaceOnce = (html, anchor, replacement) => {
    expect(html.split(anchor)).toHaveLength(2);
    return html.replace(anchor, replacement);
  };
  async function keptJourney(mutation, size = 2) {
    const traversal = 'traversing=true;try{turn(()=>{';
    const copy = 'function keptCopy(){';
    const seed = html => {
      html = replaceOnce(html, traversal, traversal +
        'if(startup.refuseTraversal){startup.refused=true;throw Error("refused traversal");}');
      if (mode === 'development') html = replaceOnce(html, copy, copy +
        'startup.copies=(startup.copies??0)+1;(startup.versions??=[]).push(keptVersion);');
      return mutation ? replaceOnce(html, keptDefault, mutation === 'omit' ? '' : 'keptCopy();'+keptDefault) : html;
    };
    await gap({variant:'first-capture-kept', holdNavigation:true, holdReply:true, seed}, async context => {
      const {page, frames, address, nativeRequest} = context;
      await page.evaluate(size => {
        for (let i=2; i<size; i++) history.pushState(null,'','#cold-'+i);
      }, size);
      const first = await entry(page);
      expect(first.state).toBeNull();
      await page.evaluate("history.pushState(null,'','#later')");
      const later = await entry(page);
      expect(later.key).not.toBe(first.key);
      await abandon(context, later);
      const copies = () => page.evaluate('startup.copies??0');
      const start = await copies(), time = performance.now();
      await page.getByTestId('keep').evaluate(node=>node.click());
      const stamped = await entry(page);
      const afterStamp = await copies();
      expect(await page.evaluate(`${read('kept')}.textContent`)).toBe('1');
      const visit = stamped.state.router.stack.at(-1)[0];
      expect(stamped.state.kept[visit]).toEqual([1]);
      await page.evaluate(`startup.refuseTraversal=true;${read('mark')}.focus({preventScroll:true})`);
      await page.evaluate(key=>navigation.traverseTo(key).finished.then(()=>{}),first.key);
      await frames();
      expect(await page.evaluate('startup.refused')).toBe(true);
      expect(await entry(page), 'refused traversal leaves its destination untouched').toEqual(first);
      const departed = await page.evaluate(key=>navigation.entries().find(row=>row.key===key).getState(),later.key);
      expect(departed.focus?.length, 'Back captures the stamped entry').toBeGreaterThan(0);
      expect(departed.kept).toEqual(stamped.state.kept);
      const afterStampedCapture = await copies();
      expect(await page.evaluate(`${read('kept')}.textContent`)).toBe('1');
      await page.evaluate(`${read('mark')}.focus({preventScroll:true});${read('scroller')}.scrollTop=39`);
      await frames();
      await page.getByTestId('away').evaluate(node=>{node.target='_top';node.click();});
      await abandonDeparture(page, await nativeRequest());
      const captured = (await entry(page)).state;
      expect(captured?.scope, 'first capture writes the session scope').toBe(stamped.state.scope);
      expect(captured.router, 'first capture writes the published router').toEqual(stamped.state.router);
      const checkKept = () => expect(captured.kept, 'first capture writes the live kept rows').toEqual(stamped.state.kept);
      if (mutation === 'omit') {
        expect(checkKept).toThrow('first capture writes the live kept rows');
        return;
      }
      checkKept();
      const afterFirstCapture = await copies();
      await page.getByTestId('mark').evaluate(node=>node.click());
      expect(await page.evaluate(`${read('marked')}.textContent`)).toBe('1');
      expect((await entry(page)).state).toEqual(captured);
      if (mode === 'development') {
        const counts = [afterStamp-start-1,afterStampedCapture-afterStamp,afterFirstCapture-afterStampedCapture];
        const checkCounts = () => expect(counts, 'keptCopy has no extra stamp or stamped-capture work and copies once on first capture').toEqual([0,0,1]);
        if (mutation === 'extra') {
          expect(checkCounts).toThrow('keptCopy has no extra stamp or stamped-capture work');
          return;
        }
        checkCounts();
        expect(await page.evaluate('startup.versions.at(-1)')).toBe(0);
        expect(await copies(), 'first capture leaves the kept version unchanged').toBe(afterFirstCapture);
        expect(await page.evaluate('navigation.entries().length')).toBe(size);
        console.info('FIRST_CAPTURE_KEPT_WORK', {size,counts,ms:performance.now()-time});
      }
      await page.reload();
      await page.waitForFunction('!!startup.resume');
      await resume(page);
      expect(await liveWithin(page)).toBe(true);
      await frames();
      const reloaded = (await entry(page)).state;
      expect(reloaded.router.stack).toEqual(captured.router.stack);
      expect(reloaded.scope).toBe(captured.scope);
      expect(await page.evaluate(`[${read('kept')}.textContent,${read('scroller')}.scrollTop]`),
        'reload restores the kept row and captured element offset').toEqual(['1',39]);
      await page.goto(new URL('/outside', address).href);
      await page.goto(address.href);
      await page.waitForFunction('!!startup.resume');
      await resume(page);
      expect(await liveWithin(page)).toBe(true);
      await frames();
      expect(await page.evaluate(`[${read('kept')}.textContent,${read('scroller')}.scrollTop]`),
        'a fresh open starts at the declared value and offset').toEqual(['0',0]);
      expect(await page.evaluate('startup.errors')).toEqual([]);
    });
  }
  test(`${engine} ${mode} first write by a capture: kept rows`, () => keptJourney(), 30000);
  if (mode === 'development') test(`${engine} ${mode} first write by a capture: kept rows with sixteen entries`, () =>
    keptJourney(undefined,16), 30000);
  test(`${engine} ${mode} first write by a capture: missing kept seed`, () => keptJourney('omit'), 30000);
  if (mode === 'development') test(`${engine} ${mode} first write by a capture: extra copy seed`, () => keptJourney('extra'), 30000);
  test(`${engine} ${mode} first write by a capture: an entry left without a stamp`, () =>
    gap({variant:'first-capture-window', holdNavigation:true, holdReply:true, outsideFirst:true}, async context => {
      const {page} = context;
      const first = await stageEarlier(page, output, mode, 'first-capture-ordinary');
      await abandon(context, first);
      await page.evaluate('document.activeElement.blur()');
      expect(await page.evaluate(`[document.activeElement===document.body,${read('scroller')}===null]`)).toEqual([true,true]);
      expect(await page.evaluate('startup.errors')).toEqual([]);
      await page.goBack();
      expect(new URL(page.url()).pathname).toBe('/outside');
      const record = await page.evaluate(key=>navigation.entries().find(row=>row.key===key).getState(),first.key);
      expect(record).toEqual(first.state);
      expect(JSON.stringify(record)).toContain('EarlierRow');
      console.info('FIRST_CAPTURE_AWAITED', {engine,mode,reason:'an entry left without a stamp',fields:Object.keys(record)});
    }), 30000);
  test(`${engine} ${mode} first write by a capture: ordinary startup writes the same records`, async () => {
    const records = seed => gap({variant:'first-capture', holdReply:true, seed}, async ({page}) => {
      await page.evaluate(`{
        startup.records=[];
        const update=navigation.updateCurrentEntry;
        navigation.updateCurrentEntry=function({state}){
          startup.records.push(structuredClone({...state,scope:state.scope?.slice(0,16)}));
          return update.call(this,{state});
        };
      }`);
      await resume(page);
      expect(await liveWithin(page)).toBe(true);
      await page.evaluate(`${read('mark')}.focus({preventScroll:true});${read('scroller')}.scrollTop=39`);
      await page.getByTestId('middle').evaluate(node=>node.click());
      return page.evaluate('startup.records');
    });
    const actual = await records();
    expect(actual[0].router.stack.map(row=>row[2])).toEqual(['/']);
    expect(actual.some(record=>record.focus?.length && record.scroll?.nodes.some(([, , y])=>y===39))).toBe(true);
    expect(actual.at(-1).router.stack.map(row=>row[2])).toEqual(['/','/middle']);
    expect(actual).toEqual(await records(withoutCaptureStamp));
  }, 30000);
  for (const earlier of ['new entry', 'unversioned record', 'another publication']) {
    test(`${engine} ${mode} first write by a capture: ${earlier}`, () =>
      gap({variant:'first-capture', holdNavigation:true, holdReply:true}, async context => {
        const {page, frames} = context;
        const writer = earlier === 'new entry' ? undefined : earlier === 'unversioned record' ? 'first-capture-ordinary' : 'inputs';
        const first = await stageEarlier(page, output, mode, writer);
        await abandon(context, first);
        await page.evaluate(`${read('mark')}.focus({preventScroll:true});${read('scroller')}.scrollTop=39`);
        await frames();
        expect(await entry(page), 'focus and scrolling leave the entry untouched').toEqual(first);
        const position = () => page.evaluate(`[document.activeElement.dataset.testid,${read('scroller')}.scrollTop]`);
        expect(await position(), 'the opener and offset are live before the push').toEqual(['mark',39]);
        if (mode === 'development') {
          const work = await page.getByTestId('middle').evaluate(node=>{
            const prototype = NavigationHistoryEntry.prototype;
            const getState = prototype.getState;
            let reads = 0;
            const start = performance.now();
            prototype.getState = function () { reads++; return getState.call(this); };
            try { node.click(); }
            finally { prototype.getState = getState; }
            return {reads, ms:performance.now()-start};
          });
          console.info('FIRST_CAPTURE_PUSH', {earlier,...work});
          expect(work.reads, 'the authored push decodes at most two history records').toBeLessThanOrEqual(2);
        } else {
          await page.getByTestId('middle').evaluate(node=>node.click());
        }
        await page.waitForURL('**/middle');
        const pushed = await entry(page);
        const captured = await capturedRoute(page, first.key, pushed.state.scope);
        await page.getByTestId('back').evaluate(node=>node.click());
        await page.waitForURL(url=>url.pathname==='/');
        await frames();
        expect((await entry(page)).key, 'authored Back traverses to the first entry').toBe(first.key);
        expect(await position(), 'Back restores the captured focus and scroll').toEqual(['mark',39]);
        await page.goForward();
        await page.waitForURL('**/middle');
        expect((await entry(page)).key, 'Forward keeps the pushed entry').toBe(pushed.key);
        expect(captured.router.stack.map(row=>row[2]), 'the capture records the router shown on the first entry').toEqual(['/']);
        expect(captured.router.next).toBeLessThan(pushed.state.router.next);
        expect(JSON.stringify(captured)).not.toContain('EarlierRow');
        await page.goBack();
        await page.reload();
        await page.waitForFunction('!!startup.resume');
        await page.evaluate('startup.resume()');
        await page.waitForFunction(isLive);
        await frames();
        const reloaded = await entry(page);
        expect(reloaded.state.scope).toBe(captured.scope);
        // A first capture has the stack that open built, since every router change stamps it.
        expect(reloaded.state.router.stack, 'reload adopts the first entry’s stack').toEqual(captured.router.stack);
        expect(await page.evaluate(`${read('scroller')}.scrollTop`), 'reload restores the saved scroller').toBe(39);
        expect(await page.evaluate('startup.errors')).toEqual([]);
      }), 30000);
  }
  test(`${engine} ${mode} first write by a capture: missing stamp seed`, () =>
    gap({variant:'first-capture', holdReply:true, seed:withoutCaptureStamp}, async ({page}) => {
      await resume(page);
      expect(await liveWithin(page)).toBe(true);
      const first = await entry(page);
      expect(first.state.scope).toBeString();
      await page.evaluate(`navigation.updateCurrentEntry({state:{}});${read('mark')}.focus({preventScroll:true})`);
      await page.getByTestId('middle').evaluate(node=>node.click());
      const pushed = await entry(page);
      expect(pushed.state.router.stack.at(-1)[2]).toBe('/middle');
      await expect(capturedRoute(page, first.key, pushed.state.scope)).rejects.toThrow('the departure capture writes the session scope');
    }), 30000);
}
