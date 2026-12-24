// Both exhaustive tables against literal markup in Chrome, through the static
// projector and the actual live DOM writer. Every difference is reported.
import { beforeAll, afterAll, test, expect } from 'bun:test';
import { readFileSync, writeFileSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { cdpBrowser } from '../../tools/browser/launch.mjs';

import {fixtureReady} from './support/browser.mjs';
const root = resolve(import.meta.dir, '../..');
let browser, session, server, data, temp;
const send = (method, params = {}) => browser.cdp.send(method, params, session);
const evaluate = async expression => {
  const result = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
};
async function navigate(url) {
  await send('Page.navigate',{url});
  await fixtureReady({evaluate}, `nodes ${url}`, `location.href===${JSON.stringify(url)}&&document.readyState==='complete'&&!!document.body`);
}
beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-nodes-'));
  const out = resolve(temp, 'cases.json');
  const cargo = Bun.spawnSync(['cargo', 'test', '-q', '-p', 'exact-static-web', '--lib', 'nodes_cases_for_browser', '--', '--ignored'],
    { cwd: root, env: { ...process.env, EXACT_NODES_CASES: out }, stdout: 'inherit', stderr: 'inherit' });
  if (cargo.exitCode) throw Error('node and property cases did not build');
  data = JSON.parse(readFileSync(out, 'utf8'));
  recorded.$runtime=data.runtime;recorded.$refused=data.refused;
  server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: request => {
    const path = new URL(request.url).pathname;
    if (['/filters', '/live_filter', '/live_offset'].includes(path)) {
      return new Response(data[path.slice(1)], {headers: {'Content-Type': 'text/html'}});
    }
    if(path==='/rows')return Response.json([{id:1},{id:2}]);
    if(path==='/image.svg')return new Response(readFileSync(resolve(root,'apps/web-fixture/nodes/image.svg')), {headers:{'Content-Type':'image/svg+xml'}});
    return new Response(path==='/static' ? data.static_page : path==='/list' ? data.list_page.replaceAll('https://nodes.example',`http://127.0.0.1:${server.port}`) : '<!doctype html><body>', {headers:{'Content-Type':'text/html'}});
  } });
  browser = await cdpBrowser();
  ({ sessionId: session } = await browser.page('about:blank'));
  await send('Emulation.setDeviceMetricsOverride', { width: 1200, height: 800, deviceScaleFactor: 1, mobile: false });
  await send('Accessibility.enable');
  await navigate(`http://127.0.0.1:${server.port}/`);
}, 120000);
afterAll(async () => { await browser?.close(); server?.stop(); if (temp) rmSync(temp, { recursive: true, force: true }); });

async function mount(cases, seed = '') {
  await evaluate(`document.body.innerHTML='';window.samples=[];${data.runtime};true`);
  return evaluate(`(async()=>{
    const cases=${JSON.stringify(cases)},seed=${JSON.stringify(seed)};
    for(const c of cases){
      const samples=[];
      for(const mode of ['generated','reference','live']){
        const host=document.createElement('div');host.style.cssText='position:relative;width:320px;height:180px;';
        document.body.append(host);const shadow=host.attachShadow({mode:'open'});
        if(mode==='live'){const k='';patch(shadow,eval(c.live));}else shadow.innerHTML=c[mode];
        const e=c.attribute==='scope'?shadow.querySelector('th'):shadow.firstElementChild.firstElementChild;
        if(mode!=='reference'){
          if(seed==='namespace'&&e.localName==='path'){const wrong=document.createElement('path');for(const a of e.attributes)wrong.setAttribute(a.name,a.value);e.replaceWith(wrong);}
          if(seed==='reference'&&c.attribute==='aria-controls')e.setAttribute('aria-controls','absent');
          if(seed==='boolean'&&c.key==='disabled=false')e.setAttribute('disabled','false');
          if(seed==='scope'&&c.attribute==='scope')e.setAttribute('scope',e.scope==='row'?'col':'row');
          if(seed==='element'&&c.attribute==='placeholder'){e.removeAttribute('placeholder');shadow.firstElementChild.setAttribute('placeholder','sample');}
        }
        samples.push(c.attribute==='scope'?shadow.querySelector('th'):shadow.firstElementChild.firstElementChild);
      }
      window.samples.push(samples);
    }
    await Promise.all(window.samples.flat().filter(e=>e.localName==='img').map(e=>e.decode()));
    return true;
  })()`);
}

function readings(cases) {
  const read = (e, c) => {
    const box = e.getBoundingClientRect(), host = e.getRootNode().host.getBoundingClientRect();
    const attributes = Object.fromEntries([...e.attributes].filter(a => !['data-k','data-exact-layout'].includes(a.name)).sort((a,b)=>a.name.localeCompare(b.name)).map(a => [a.name,a.value]));
    const property = c.attribute?.startsWith('aria-') ? 'aria' + c.attribute.slice(5).split('-').map(s=>s[0].toUpperCase()+s.slice(1)).join('')
      : ({'tabindex':'tabIndex','maxlength':'maxLength','inputmode':'inputMode','enterkeyhint':'enterKeyHint','viewBox':'viewBox'}[c.attribute] ?? c.attribute);
    let value = property && e[property];
    if(value?.baseVal !== undefined)value=typeof value.baseVal==='object' ? value.baseVal.valueAsString ?? value.baseVal.toString() : value.baseVal;
    if(typeof value==='object'&&value!==null)value=String(value);
    const refs = c.attribute && /^(aria-(controls|labelledby|describedby|activedescendant)|popovertarget|commandfor)$/.test(c.attribute)
      ? (e.getAttribute(c.attribute)||'').split(/\s+/).filter(Boolean).map(id=>{const target=e.getRootNode().getElementById(id);return target ? [target.localName,target.id] : 'unresolved:'+id;}) : [];
    return {tag:e.localName,namespace:e.namespaceURI,attributes,value,refs,
      box:e.getClientRects().length?[box.x-host.x,box.y-host.y,box.width,box.height]:'none',objectFit:getComputedStyle(e).objectFit,
      image:e.localName==='img' ? [e.complete,e.naturalWidth,e.naturalHeight] : null};
  };
  return window.samples.map((samples,i)=>samples.map(e=>read(e,cases[i])));
}

async function ax(index, mode) {
  const result = await send('Runtime.evaluate', { expression: `samples[${index}][${mode}]` });
  const { node } = await send('DOM.describeNode', { objectId: result.result.objectId });
  const { nodes } = await send('Accessibility.getPartialAXTree', { backendNodeId: node.backendNodeId, fetchRelatives: false });
  return nodes.map(n=>({ignored:n.ignored,role:n.role?.value,name:n.name?.value,value:n.value?.value,
    properties:(n.properties||[]).filter(p=>p.name!=='focused').map(p=>[p.name,p.value.value ?? p.value.relatedNodes?.map(r=>({idref:r.idref,text:r.text}))])}));
}

const recorded = {};
async function compare(cases, seed = '') {
  await mount(cases, seed);
  const values = await evaluate(`(${readings})(${JSON.stringify(cases)})`);
  const differs = {};
  for (let i=0;i<cases.length;i++) {
    const readings = values[i], trees = await Promise.all([0,1,2].map(mode=>ax(i,mode)));
    const failures=[];
    for(const mode of [0,2]){
      if(JSON.stringify(readings[mode])!==JSON.stringify(readings[1]))failures.push({mode:mode?'live':'static',read:readings[mode],reference:readings[1]});
      if(JSON.stringify(trees[mode])!==JSON.stringify(trees[1]))failures.push({mode:mode?'live':'static',ax:trees[mode],referenceAX:trees[1]});
    }
    if(failures.length)differs[cases[i].key]=failures;
    if(!seed)recorded[cases[i].key]={generated:cases[i].generated,live:cases[i].live,reference:cases[i].reference,same:failures.length===0};
  }
  return differs;
}

for(const table of ['kinds','properties'])test(`every projected ${table} row matches literal browser markup`,async()=>{
  const differs=await compare(data[table]);
  console.info(`${table}: ${data[table].length} cases, ${Object.keys(differs).length} differ; ${data.refused.length} other dispositions carry reasons`);
  if(process.env.EXACT_NODES_RECORD==='1')writeFileSync(resolve(root,'web/tests/nodes-chrome.json'),JSON.stringify(recorded,null,1)+'\n');
  expect(differs,JSON.stringify(differs,null,1)).toEqual({});
},120000);

test('namespace, unresolved reference, false presence and wrong element seeds are refused',async()=>{
  for(const [seed,table,key] of [['namespace','kinds','SvgPath'],['reference','properties','accessibilityControls="target"'],['boolean','properties','disabled=false'],['element','properties','placeholder="sample"'],['scope','properties','scope="col"']]){
    const c=data[table].find(c=>c.key===key);expect(c).toBeDefined();
    expect(await compare([c])).toEqual({});
    expect(Object.keys(await compare([c],seed))).toEqual([key]);
  }
},120000);

async function pixels(testid) {
  const boxes=await evaluate(`(()=>{
    const style=document.createElement('style');style.textContent='svg path{fill:#e06020;stroke:#123456;stroke-width:2px}svg circle{cx:46px;cy:16px;r:10px;fill:#2468c0;stroke:#123456;stroke-width:2px}';document.head.append(style);
    const reference=document.createElement('div');reference.innerHTML='<svg viewBox="0 0 64 64" style="width:64px;height:64px"><path d="M4 4H28V28H4Z"></path><circle></circle></svg>';document.body.append(reference);
    return [document.querySelector('[data-testid="${testid}"]'),reference.firstChild].map(e=>{const b=e.getBoundingClientRect();return {x:b.x+scrollX,y:b.y+scrollY,width:b.width,height:b.height,scale:1};});
  })()`);
  const pictures=[];
  for(const clip of boxes)pictures.push(await send('Page.captureScreenshot',{clip,captureBeyondViewport:true,fromSurface:true}));
  expect(pictures[0].data).toEqual(pictures[1].data);
}

test('static vectors, browser-loaded image and live list elements match the platform',async()=>{
  await navigate(`http://127.0.0.1:${server.port}/static`);
  expect(await evaluate(`document.querySelectorAll('script').length`)).toBe(0);
  await pixels('vector');
  const image=await evaluate(`(async()=>{const e=document.querySelector('[data-testid="image"]');await e.decode();const b=e.getBoundingClientRect();return [e.localName,e.naturalWidth,e.naturalHeight,b.width,b.height,getComputedStyle(e).objectFit]})()`);
  expect(image).toEqual(['img',40,20,80,40,'contain']);
  await navigate(`http://127.0.0.1:${server.port}/list`);
  await fixtureReady({evaluate}, 'nodes list', `!!document.querySelector('[data-testid="path-2"]')`);
  expect(await evaluate(`['vector-1','path-1','circle-1','vector-2','path-2','circle-2'].map(id=>document.querySelector('[data-testid="'+id+'"]').namespaceURI)`)).toEqual(Array(6).fill('http://www.w3.org/2000/svg'));
  await pixels('vector-1');
  expect(await evaluate(`['row-disabled-1','row-disabled-2'].map(id=>{const e=document.querySelector('[data-testid=\"'+id+'\"]');return [e.disabled,e.hasAttribute('disabled')]})`)).toEqual([[false,false],[true,true]]);
  expect(await evaluate(`(()=>{const e=document.querySelector('[data-testid="blocked"]'),button=document.querySelector('[data-testid="flip"]'),seen=[e.disabled,e.hasAttribute('disabled')];button.click();seen.push(e.disabled,e.hasAttribute('disabled'));button.click();seen.push(e.disabled,e.hasAttribute('disabled'));return seen})()`)).toEqual([false,false,true,true,false,false]);
  expect(await evaluate(`(()=>{const e=document.querySelector('[data-testid="progress"]');return [e.localName,e.value,e.max]})()`)).toEqual(['progress',25,100]);
  expect(await evaluate(`(()=>{const e=document.querySelector('[data-testid="scroll"]');return [getComputedStyle(e).overflow,e.scrollWidth>e.clientWidth,e.scrollHeight>e.clientHeight]})()`)).toEqual(['auto',true,true]);
},120000);

test('a changing offset alone updates the filter', async () => {
  await navigate(`http://127.0.0.1:${server.port}/live_offset`);
  const offset = () => evaluate("document.querySelector('feOffset').dy.baseVal");
  expect(await offset()).toBe(3);
  await evaluate("document.querySelector('button').click()");
  expect(await offset()).toBe(4);
});

test('filter and primitive regions keep their units on activation and updates', async () => {
  const attributes = () => evaluate(`[
    document.querySelector('filter').getAttribute('height'),
    document.querySelector('feOffset').getAttribute('width'),
    document.querySelector('feOffset').dy.baseVal
  ]`);
  expect(data.live_filter).toMatch(/<filter [^>]*height="60"/);
  await navigate(`http://127.0.0.1:${server.port}/live_filter`);
  expect(await attributes()).toEqual(['60', '60%', 3]);
  await evaluate("document.querySelector('button').click()");
  expect(await attributes()).toEqual(['80', '80%', 4]);
});

const raised = `<svg width="160" height="80" viewBox="0 0 160 80" style="background:#808080">
  <defs>
    <filter id="raised" filterUnits="userSpaceOnUse" x="0" y="0" width="160" height="80" color-interpolation-filters="sRGB">
      <feOffset in="SourceAlpha" dy="3"/>
      <feGaussianBlur stdDeviation="1.2"/>
      <feComposite in="SourceAlpha" operator="out"/>
      <feColorMatrix values="0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0 0 0 0.8 0" result="light"/>
      <feOffset in="SourceAlpha" dy="-3.6"/>
      <feGaussianBlur stdDeviation="2.4"/>
      <feComposite in="SourceAlpha" operator="out"/>
      <feColorMatrix values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 0.15 0" result="dark"/>
      <feMerge>
        <feMergeNode in="SourceGraphic"/>
        <feMergeNode in="dark"/>
        <feMergeNode in="light"/>
      </feMerge>
    </filter>
  </defs>
  <path d="M20 40H140" fill="none" stroke="#406090" stroke-width="12" stroke-linecap="round" filter="url(#raised)"/>
</svg>`;

test('the raised stroke and both inner layers match plain SVG', async () => {
  async function layers(path) {
    await navigate(`http://127.0.0.1:${server.port}/${path}`);
    if (!path) await evaluate(`document.body.innerHTML=${JSON.stringify(raised)}`);
    const clip = await evaluate(`(() => {
      const {x,y,width,height}=document.querySelector('svg').getBoundingClientRect();
      return {x,y,width,height,scale:1};
    })()`);
    const capture = async () => (await send('Page.captureScreenshot', {clip})).data;
    const merged = await capture();
    await evaluate("window.light=document.querySelector('feMergeNode[in=light]'); light.remove()");
    const dark = await capture();
    await evaluate("document.querySelector('feMergeNode[in=dark]').replaceWith(light)");
    const highlight = await capture();
    expect(new Set([merged, dark, highlight]).size).toBe(3);
    return [merged, dark, highlight];
  }
  for (const deviceScaleFactor of [1, 2]) {
    await send('Emulation.setDeviceMetricsOverride', {width: 1200, height: 800, deviceScaleFactor, mobile: false});
    expect(await layers('filters')).toEqual(await layers(''));
  }
});
