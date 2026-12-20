import {beforeAll,afterAll,describe,test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {blurRedirectTests} from './support/blur-redirects.mjs';
import {fixtureReady} from './support/browser.mjs';
import {seedChunk} from './route-loading/literal-browser.mjs';
import {routeScripts} from './support/route-scripts.mjs';
describe('turn correctness',()=>{
let temp;
const published=process.env.EXACT_TURN_CASES;
function once(s,a,b){if(s.split(a).length!==2)throw Error('seed needs one anchor: '+a);return s.replace(a,b)}
beforeAll(async()=>{
 temp=published??mkdtempSync(resolve(tmpdir(),'exact-turn-cases-'));
 if(!published){
  const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','turn-correctness'],{env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_TURN_CASES:temp},stdout:'inherit',stderr:'inherit'});
  expect(await child.exited).toBe(0);
 }
},120000);
afterAll(()=>{if(temp&&!published)rmSync(temp,{recursive:true,force:true})});

function serveCase(name,mutate){
 const source=readFileSync(resolve(temp,name+'.html'),'utf8');
 const scripts=routeScripts();
 const site=name.startsWith('blur-')?resolve(temp,name):null;
 let html,boot;
 if(name==='blur-shell-release'){
  const path=source.match(/<script src="(\/assets\/session\.[a-f0-9]+\.js)">/)[1];
  boot={path,body:mutate(readFileSync(resolve(site,path.slice(1)),'utf8'))};
  html=source;
 }else if(name.startsWith('blur-store')&&!source.includes('const loadNav=')){
  const map=JSON.parse(source.match(/<script type="importmap">([^<]+)<\/script>/)[1]);
  const paths=Object.keys(map.integrity);
  expect(paths).toHaveLength(1);
  boot=seedChunk(site,paths[0],mutate);
  html=boot.seal(source);
 }else html=site?scripts.edit(site,source,mutate):mutate(source);
 return Bun.serve({hostname:'127.0.0.1',port:0,fetch(request){
  const {pathname}=new URL(request.url);
  if(pathname==='/__outside')return new Response('<!doctype html><title>Outside</title>',{headers:{'content-type':'text/html'}});
  if(pathname===boot?.path)return new Response(boot.body,{headers:{'content-type':'text/javascript'}});
  if(site&&pathname.startsWith('/regions/'))return scripts.region(site,pathname);
  if(site&&/^\/assets\/app\.[a-f0-9]+\.mjs$/.test(pathname)){
   return new Response(readFileSync(resolve(site,pathname.slice(1))),{headers:{'content-type':'text/javascript'}});
  }
  return new Response(html,{headers:{'content-type':'text/html'}});
 }});
}

async function page(name,check,mutate=s=>s,ready=`!!document.body?.sessionHost`,init='',options){
 const server=serveCase(name,mutate);
 let browser;
 try{
  browser=await cdpBrowser(options);
  const {sessionId}=await browser.page();
  const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
  await send('Page.enable');
  await send('Page.addScriptToEvaluateOnNewDocument',{source:"globalThis.pageErrors=[];addEventListener('error',e=>pageErrors.push(e.message));"+init});
  await send('Page.navigate',{url:server.url.href});
  await fixtureReady({evaluate},name,ready);
  await evaluate(`globalThis.get=id=>document.querySelector('[data-testid="'+id+'"]');globalThis.click=id=>get(id).click();`);
  return await check(evaluate,send);
 }finally{
  server.stop(true);
  await browser?.close();
 }
}

async function controls(evaluate){
 return evaluate(`(()=>{const outcomes=[];for(const id of ['single','multi']){const n=get(id);n.value=' ';n.dispatchEvent(new InputEvent('input',{bubbles:true,data:' '}));outcomes.push([id,n.value,get('accepted').textContent]);n.dispatchEvent(new CompositionEvent('compositionstart',{bubbles:true}));n.value=' x ';n.dispatchEvent(new InputEvent('input',{bubbles:true,isComposing:true,data:' x '}));outcomes.push([id,n.value,get('accepted').textContent]);n.dispatchEvent(new CompositionEvent('compositionend',{bubbles:true,data:' x '}));outcomes.push([id,n.value,get('accepted').textContent]);n.dispatchEvent(new InputEvent('input',{bubbles:true,data:' x '}));n.value='';n.dispatchEvent(new InputEvent('input',{bubbles:true,data:''}));}return outcomes;})()`);
}
// Composition defers rewrites while the input reader receives the marked text.
const wantedControls=[['single','',''],['single',' x ','x'],['single','x','x'],['multi','',''],['multi',' x ','x'],['multi','x','x']];
test('every controlled event path repairs the accepted value and respects composition',async()=>{
 expect(await page('controls',controls)).toEqual(wantedControls);
});
test('omitting the multiple-listener repair is refused by the control outcome check',async()=>{
 const seen=await page('controls',controls,s=>once(s,'if(r.contains(n))controlRepair(n);',
   "if(r.contains(n)&&n.dataset.testid!=='multi')controlRepair(n);"));
 const seed=structuredClone(wantedControls);
 seed[3]=['multi',' ',''];
 expect(seen).toEqual(seed);
});

function cacheProbe(s){return once(s,'function kept(',`r.cacheCounts=()=>({bindings:bindingCache.size,regions:regionCache.size,derives:typeof deriveCache==='undefined'?0:deriveCache.size});function kept(`)}
async function churn(evaluate,n){
 return evaluate(`(()=>{const start=performance.now();for(let i=0;i<${n};i++){click('next');document.body.routeCheck.move('push','/detail');document.body.routeCheck.move('back','');}const counts=document.body.cacheCounts();return {n:${n},mounted:document.querySelectorAll('[data-testid=row]').length,text:get('row').textContent,ms:performance.now()-start,...counts};})()`);
}
function lifetimeFailures(rows){return rows.filter(r=>r.mounted!==1||r.text!=='Row '+r.n||r.bindings+r.regions+r.derives>16+8*r.mounted)}
test('stateless cache entries are bounded by mounted rows after eightfold distinct lifetimes',async()=>{
 const rows=[];for(const n of [8,64])rows.push(await page('lifetime',e=>churn(e,n),cacheProbe));
 console.info('TURN_LIFETIMES='+JSON.stringify(rows));expect(lifetimeFailures(rows)).toEqual([]);
});

test('unreleased cache entries fail the same mounted-row bound',async()=>{
 const rows=[];for(const n of [8,64])rows.push(await page('lifetime',e=>churn(e,n),s=>cacheProbe(once(s,'cache.delete(key.slice(2));','void 0;'))));
 expect(lifetimeFailures(rows).length).toBe(2);console.info('TURN_SEED_REFUSED=unreleased stateless cache entries');
});

async function enclosed(evaluate,send){
 const read=()=>evaluate(`['first','second'].map(name=>{const n=get('press-'+name);return n?[!!n.closest('[inert]'),getComputedStyle(n).visibility,n.textContent]:null;})`);
 const states=[await read()];
 for(const name of ['second','first']){
  await evaluate(`document.body.routeCheck.move('select','${name}')`);states.push(await read());
  const point=await evaluate(`(()=>{const b=get('press-${name}')?.getBoundingClientRect();return b?{x:b.x+b.width/2,y:b.y+b.height/2}:null;})()`);
  if(point)for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,...point,button:'left',clickCount:1});
 }
 return {states,last:await read()};
}
const wantedEnclosed={states:[[[false,'visible','0'],null],[[true,'hidden','0'],[false,'visible','0']],[[false,'visible','1'],[true,'hidden','1']]],last:[[false,'visible','2'],[true,'hidden','1']]};
test('navigation dependencies cross enclosing tab containers in both directions',async()=>{
 expect(await page('enclosed',enclosed)).toEqual(wantedEnclosed);
});

test('omitting the enclosing container navigation input fails the same tab check',async()=>{
 const from="kept('n6',k,[s0,nav,items]";
 expect(await page('enclosed',enclosed,s=>once(s,from,"kept('n6',k,[s0,items]"))).not.toEqual(wantedEnclosed);
});

async function refusal(evaluate){return evaluate(`(()=>{const states=[[get('count').textContent,document.body.exact.verdict]];click('refuse');states.push([get('count').textContent,document.body.exact.verdict]);click('accept');states.push([get('count').textContent,document.body.exact.verdict]);return states;})()`)}
const wantedRefusal=[['0','Accepted'],['0','CommitRefused'],['2','Accepted']];
test('a refused local preparation cannot supply a later accepted version',async()=>{
 expect(await page('refusal',refusal)).toEqual(wantedRefusal);
});
test('keeping speculative entries is refused by the same retry outcome check',async()=>{
 expect(await page('refusal',refusal,s=>once(s,'function putBack(saved){cacheRefuse();',"function putBack(saved){if(typeof cacheUndo!=='undefined')cacheUndo=null;"))).not.toEqual(wantedRefusal);
});

async function covered(evaluate){return evaluate(`(()=>{for(const id of [0,1]){const n=get('draft-'+id);n.value='edited'+id;n.dispatchEvent(new InputEvent('input',{bubbles:true,data:n.value}));}click('other');click('remove');click('restore');click('home');return [0,1].map(id=>get('draft-'+id).value);})()`)}
async function coveredModes(name, mutate=s=>s){
 return [
  await page(name,covered,mutate),
  await page(name+'-release',covered,mutate,`!!document.querySelector('[data-testid=other]')?.onclick`),
 ];
}
const retiredDrafts=[['','edited1'],['','edited1']];
test('covered removal retires only the removed owner before equal reinsertion',async()=>{
 expect(await coveredModes('covered')).toEqual(retiredDrafts);
});
test('ignoring covered membership is refused by the same retirement check',async()=>{
 expect(await coveredModes('covered',s=>once(s,'function scopeCovered(identity,old,version,members,site,key){','function scopeCovered(identity,old,version,members,site,key){return old;'))).toEqual([['edited0','edited1'],['edited0','edited1']]);
});

test('covered conditional removal retires local state without removing its row key',async()=>{
 expect(await coveredModes('covered-arm')).toEqual(retiredDrafts);
});

async function releaseLiteral(evaluate){return evaluate(`(()=>{const n=get('draft');n.value='12';n.dispatchEvent(new InputEvent('input',{bubbles:true,data:'12'}));return [n.value,get('number').textContent,pageErrors];})()`)}
test('authored development marker text cannot instrument a release number helper',async()=>{
 expect(await page('release-literal',releaseLiteral,s=>s,`document.readyState==='complete'`)).toEqual(['12','12',[]]);
});
test('instrumenting a release helper is refused by the same authored-marker page',async()=>{
 const result=await page('release-literal',releaseLiteral,s=>once(s,'$num=s=>{','$num=s=>{$work.parses++;'),`document.readyState==='complete'`);
 expect(result).not.toEqual(['12','12',[]]);expect(result[2].join()).toContain('$work is not defined');
});

async function numericStyle(evaluate){return evaluate(`(()=>{const widths=[getComputedStyle(get('choice')).width];click('next');widths.push(getComputedStyle(get('choice')).width);click('next');widths.push(getComputedStyle(get('choice')).width);return widths;})()`)}
test('numeric derives retain finite style alternatives through publication',async()=>{
 expect(await page('numeric-style',numericStyle,s=>s,`document.readyState==='complete'`)).toEqual(['20px','40px','40px']);
});
test('a wrong numeric style alternative fails the same presented-width check',async()=>{
 expect(await page('numeric-style',numericStyle,s=>once(s,'width:40px;','width:41px;'),`document.readyState==='complete'`)).not.toEqual(['20px','40px','40px']);
});

async function nestedFocus(evaluate,n=8){return evaluate(`(async()=>{click('load-${n}');get('focus').focus();const before=navigation.entries().length;document.body.turnWork.turns=0;document.body.routeCheck.move('push','/detail');await new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)));return {turns:document.body.turnWork.turns,entries:navigation.entries().length-before,path:location.pathname,saves:get('saves').textContent,focused:document.activeElement.textContent==='detail'&&document.activeElement.tabIndex===-1,errors:pageErrors,retained:document.querySelectorAll('[data-testid=retained]').length};})()`)}
const wantedFocus={turns:2,entries:1,path:'/detail',saves:'1',focused:true,errors:[],retained:8};
test('native blur during history publication stays inside the nested commit depth',async()=>{
 for(const n of [8,64]){const actual=await page('focus',e=>nestedFocus(e,n));console.info('TURN_NESTED_FOCUS='+JSON.stringify(actual));expect(actual).toEqual({...wantedFocus,retained:n});}
});
test('non-reentrant publication is refused by the same native blur check',async()=>{
 const mutate=s=>{
  s=once(once(once(s,',publishing=0',',publishing=false'),'publishing++;try{if(publishing>1)return;','publishing=true;try{'),'published=nav;}finally{publishing--;}','published=nav;}finally{publishing=false;}');
  s=once(s,`if(published&&(published.stack.at(-1)!==routeTop()&&(traversing===true||nav.stack.length<published.stack.length&&nav.tab===published.tab)||published.stack.at(-1)[0]!==routeTop()[0]&&(document.activeElement._retireBlur)))routeFocus();`,'');
  const hold = 'if(target||pending&&!traversing&&!changed&&prev===top){';
  return once(s,hold,'if(changed)routeFocus();'+hold);
 };
 const actual=await page('focus',e=>nestedFocus(e,8),mutate);
 expect(actual.entries).toBe(2);
});

async function signup(evaluate,refuse=false){
 const ready=signal=>fixtureReady({evaluate},'storefront',signal);
 await evaluate(`{
  const send=window.fetch;
  window.posts=[];
  let blurred=false;
  window.fetch=function(url,options){
   if(url!=='https://storefront.example/api/vip')return send.call(this,url,options);
   posts.push([options.method,location.pathname,blurred]);
   if(${refuse}&&posts.length===2)throw new TypeError('VIP offline');
   return Promise.resolve(Response.json({ok:true,message:'Joined '+posts.length}));
  };
  window.join=(depart=false)=>{
   const field=get('vip-input');
   field.value='guest@storefront.example';
   field.dispatchEvent(new Event('input',{bubbles:true}));
   if(!depart)return click('vip-submit');
   field.focus();
   field.addEventListener('blur',()=>{blurred=true},{once:true});
   click('nav-order');
  };
  join();
 }`);
 await ready("pageErrors.length||get('vip-status')?.textContent==='Joined 1'");
 if(!await evaluate('pageErrors.length')){
  await evaluate("join(true)");
  await ready("pageErrors.length||location.pathname==='/order'&&!!get('menu-card')&&!navigation.transition");
 }
 const arrived=refuse&&await evaluate(`[location.pathname,navigation.currentEntry.getState()?.router?.stack.at(-1)[2],
  !!get('menu-card')?.getClientRects().length]`);
 if(await evaluate('!pageErrors.length&&posts.length===2')){
  await evaluate("click('nav-home')");
  await ready("pageErrors.length||location.pathname==='/'&&"+(refuse?
   "get('vip-failure')?.textContent==='offline'":"get('vip-status')?.textContent==='Joined 2'"));
  if(!await evaluate('pageErrors.length'))await evaluate('join()');
  await ready("pageErrors.length||get('vip-status')?.textContent==='Joined 3'");
 }
 const result=await evaluate('[posts,get("vip-status")?.textContent??null,[...new Set(pageErrors)]]');
 return refuse?[arrived,...result]:result;
}
for(const variant of ['shared','local','timed']){
 test('a focused '+variant+' field submits on blur through the deferred navigation module',async()=>{
  const name=variant==='shared'?'blur-store':'blur-store-'+variant;
  const run=(mutate,refuse=false)=>page(name,e=>signup(e,refuse),source=>{
   expect(source).toContain('const loadNav=');
   expect(source).not.toContain('function routeFocus(');
   const checked=once(mutate(source),'location.assign(event.destination.url);','pageErrors.push(error.message);');
   return once(checked,'turn.error=error;', 'turn.error=error;pageErrors.push(error.message);');
  },"!!document.querySelector('[data-testid=vip-input]')");
  const submissions=afterBlur=>[[['POST','/',false],['POST','/order',afterBlur],['POST','/',true]],'Joined 3',[]];
  expect(await run(s=>s)).toEqual(submissions(true));
  const missing=[[['POST','/',false]],null,[]];
  if(variant==='local'){
   const early=await run(s=>once(s,'function commitView(){routeCommit();','function commitView(){patch(r,prepared);routeCommit();'));
   expect(early).toEqual(missing);
  }else if(variant==='shared'){
   expect(await run(s=>s,true)).toEqual([['/order','/order',true],...submissions(true)]);
   const rollback=await run(s=>once(s,'catch(error){queueMicrotask(','catch(error){throw error;queueMicrotask('),true);
   expect(rollback).toEqual([['/order','/order',false],submissions(true)[0].slice(0,2),'Joined 1',['VIP offline']]);
   expect(await run(s=>once(s,'if(!routeBlur.field){','if(true){'))).toEqual(submissions(false));
   expect(await run(s=>once(s,'try{return run(e)}finally{','try{}finally{'))).toEqual(missing);
  }
 });
}

for(const [variant,path,visible] of [['control','/order','menu-card'],['redir','/','home-page'],['nested','/catering','catering-page']]){
 test('a forwarded field action keeps the storefront and intercepted link in sync on '+variant,async()=>{
  const name='blur-tx-'+variant;
  const result=await page(name,async evaluate=>{
   await evaluate(`{
    const input=get('vip-input');
    input.value='visitor@example.com';
    input.dispatchEvent(new Event('input',{bubbles:true}));
   }`);
   const ready=signal=>fixtureReady({evaluate},name,signal);
   await ready("!!navigation.currentEntry?.getState()?.router");
   await evaluate(`{
    window.blurs=0;
    get('first').addEventListener('blur',()=>blurs++);
    get('first').focus();
    click('nav-order');
   }`);
   // A blur redirect can still be loading its page after the link transition ends.
   await ready("blurs&&!navigation.transition&&!!navigation.currentEntry.getState()?.router");
   return evaluate(`[location.pathname,get('route').textContent,navigation.currentEntry.getState()?.router?.stack.at(-1)[2],
    !!get('${visible}')?.getClientRects().length,blurs,pageErrors]`);
  },undefined,"!!document.querySelector('[data-testid=vip-input]')");
  expect(result).toEqual([path,path,path,true,1,[]]);
 });
}
for(const name of ['blur-store-timed','blur-window-store']){
 test(name+' keeps an accepted visit when the field timer cannot start',async()=>{
  const run=mutate=>page(name,async e=>{
   if(await e('pageErrors.length'))return e('pageErrors');
   await e(`{
    window.sent=[];
    const fetchPage=window.fetch;
    window.fetch=(url,options)=>{
     if(url!=='https://storefront.example/api/vip')return fetchPage(url,options);
     sent.push([options.method,location.pathname]);
     return new Promise(()=>{});
    };
    window.open=url=>{sent.push(['open',url,location.pathname]);return null};
    if(${name==='blur-window-store'})click('vip-submit');
    const field=get('vip-input');
    field.value='guest@storefront.example';
    field.dispatchEvent(new Event('input',{bubbles:true}));
    field.focus();
    (${rejectTimer})(false);
    click('nav-order');
   }`);
   await fixtureReady({evaluate:e},name,"pageErrors.length||!navigation.transition&&location.pathname==='/order'");
   return e(`[location.pathname,navigation.currentEntry.getState()?.router?.stack.at(-1)[2],
    !!get('menu-card')?.getClientRects().length,reports,sent,pageErrors]`);
  },s=>once(mutate(s),'turn.error=error;', 'turn.error=error;pageErrors.push(error.message);'),
  "pageErrors.length||!!document.querySelector('[data-testid=vip-input]')",`(${singleTimer})()`);
  const cold=name==='blur-window-store'?[['open','/order','/']]:[];
  const sends=[...cold,['POST','/order']];
  if(cold.length)sends.push(['open','/order','/order']);
  expect(await run(s=>s)).toEqual(['/order','/order',true,1,sends,[]]);
  const lost=await run(s=>once(s,'if(beforeRoute===','if(true||beforeRoute==='));
  expect(lost).toEqual(['/order','/order',false,0,cold,['timer refused']]);
 });
}

async function storefrontLinks(){
 const read=()=>[location.pathname,navigation.currentEntry.getState()?.router?.stack.at(-1)[2],
  ['home','order','about'].find(id=>get(id+'-page'))];
 const start=navigation.entries().length;
 click('nav-order');
 await navigation.transition.finished;
 if(pageErrors.length)return [read(),pageErrors];
 const journey=[read()];
 await navigation.back().finished;
 journey.push(read());
 await navigation.forward().finished;
 journey.push(read());
 const request=window.fetch, held=Promise.withResolvers(), fetched=Promise.withResolvers();
 window.fetch=async(...args)=>{
  fetched.resolve();
  await held.promise;
  return request(...args);
 };
 click('nav-about');
 const done=navigation.transition.finished;
 await fetched.promise;
 const field=get('vip-input');
 field.value='edit@example.com';
 field.dispatchEvent(new Event('input',{bubbles:true}));
 const pending=read();
 held.resolve();
 await done.catch(e=>pageErrors.push(e.name));
 return [journey,pending,read(),field.value,navigation.entries().length-start,pageErrors];
}
test('deferred links preserve Back and Forward and the pending address during input',async()=>{
 // A fallback download can intercept the same URL again and hide the first failure.
 const run=mutate=>page('blur-store',evaluate=>evaluate(`(${storefrontLinks})()`),s=>once(mutate(s),
  'location.assign(event.destination.url);','pageErrors.push(error.message);'),
  "!!document.querySelector('[data-testid=vip-input]')");
 const order=['/order','/order','order'];
 const result=await run(s=>s);
 expect(result).toEqual([[order,['/','/','home'],order],['/about',null,'order'],
  ['/about','/about','about'],'edit@example.com',2,[]]);
 const stale=await run(s=>once(s,'if(navMod)return navMod.onEntryChange(e);',
  "if(e.navigationType==='traverse')return;$&"));
 expect(stale).toEqual([[order,['/',null,'order'],order],...result.slice(1)]);
 const eager=await run(s=>once(s,'function routeCommit(){',
  "function routeCommit(){if(traversing==='link'&&routeTop()[2]!==location.pathname)history.replaceState(null,'',routeTop()[2]);"));
 expect(eager).toEqual([result[0],order,order,'edit@example.com',2,['AbortError']]);
});

function staticBlur(evaluate){
 return evaluate(`(()=>{
   get('name').focus();
   get('name').blur();
   return [get('count').textContent,document.documentElement.style.colorScheme,pageErrors];
  })()`);
}
test('static route documents handle blur without shipping the inactive router',async()=>{
 for(const name of ['blur-static','blur-static-release']){
  const routed=name==='blur-static';
  const result=await page(name,staticBlur,s=>{
   for(const marker of ['function routeFocus(','routeBlur','_retireBlur']){
    expect(s.includes(marker),name+' '+marker).toBe(routed);
   }
   return s;
  },"document.readyState==='complete'");
  expect(result).toEqual(['1','light',[]]);
 }
 const skipped=await page('blur-static-release',staticBlur,s=>once(s,'releaseScheme(previousScheme);',''),
  "document.readyState==='complete'");
 expect(skipped).toEqual(['1','',[]]);
});

function singleTimer(){
 let pending,now=0;
 window.armed=[];
 window.exactClock={
  now:()=>now,
  set(f,delay){armed.push([delay,location.pathname]);return pending=f},
  clear(id){if(id===pending)pending=undefined},
 };
 window.fire=()=>{now=300;pending?.()};
}
function timerBlur(refuse){
 const push=history.pushState;
 history.pushState=function(...args){
  if(refuse)throw new DOMException('history write rejected','SecurityError');
  return push.apply(this,args);
 };
 get('modal-blur').focus();
 click('push');
 const before=get('ticks').textContent;
 fire();
 return [location.pathname,armed,before,get('ticks').textContent,pageErrors];
}
function rejectTimer(focus=true){
 const refused=new TypeError('timer refused'),set=exactClock.set,log=console.error;
 window.reports=0;
 console.error=error=>{if(error===refused)reports++;else log(error)};
 exactClock.set=()=>{exactClock.set=set;throw refused};
 if(focus)get('modal-blur').focus();
}
for(const name of ['blur-timer','blur-timer-release','blur-delay','blur-delay-release']){
 test(name+' keeps an accepted redirect when the clock refuses its first deadline',async()=>{
  const run=mutate=>page(name,async e=>{
   await e(`click('push');(${rejectTimer})();navigation.back().finished.catch(e=>{if(e.name!=='AbortError')throw e})`);
   const saved=await e(`[location.pathname,get('route').textContent,get('blurred').textContent,
    navigation.currentEntry.getState().router.stack.at(-1)[2],navigation.canGoForward,reports]`);
   await e("click('list');fire()");
   return [saved,await e("[location.pathname,get('ticks').textContent,armed,pageErrors]")];
  },mutate,"!!navigation.currentEntry?.getState()?.router",`(${singleTimer})();`);
  const arrival=count=>['/other','/other',count,'/other',true,1];
  expect(await run()).toEqual([arrival('1'),['/','1',[[300,'/']],[]]]);
  const rollback=s=>once(s,'if(beforeRoute===','if(true||beforeRoute===');
  expect(await run(rollback)).toEqual([['/other','/detail','0','/other',true,0],['/','0',[],[]]]);
  const replay=await run(s=>once(rollback(s),'||routeBlur.arrival!==arrival',''));
  expect(replay).toEqual([arrival('0'),['/detail','0',[],[]]]);
 });
 test(name+' arms the final timer only after the browser accepts the redirect',async()=>{
  const run=(refuse,mutate=s=>s)=>page(name,evaluate=>evaluate(`(${timerBlur})(${refuse})`),
   mutate,"!!navigation.currentEntry?.getState()?.router",`(${singleTimer})();`);
  expect(await run(true)).toEqual(['/',[],'0','0',[]]);
  expect(await run(false)).toEqual(['/other',[[300,'/other']],'0','1',[]]);
  const early=await run(true,s=>once(s,'if(!routeBlur.field){const {timing}=routeBlur;',
   'if(true){'));
  expect(early).toEqual(['/',[[300,'/']],'0','1',[]]);
  const stale=await run(false,s=>once(s,'const {timing}=routeBlur;',''));
  expect(stale).toEqual(['/other',[],'0','0',[]]);
 });
}

function schemeBlur(field,refuse){
 const style=document.documentElement.style;
 const cookie=()=>document.cookie.split('; ').find(value=>value.startsWith('exact-scheme-'));
 const scheme=()=>[style.colorScheme,cookie()?.split('=')[1]??''];
 const push=history.pushState;
 let atPush;
 history.pushState=function(...args){
  atPush=scheme();
  if(refuse)throw new DOMException('history write rejected','SecurityError');
  return push.apply(this,args);
 };
 get(field).focus();
 click('push');
 return [location.pathname,atPush,scheme(),pageErrors];
}
for(const name of ['blur-scheme','blur-scheme-release']){
 test(name+' keeps the last accepted scheme choice until the history write succeeds',async()=>{
  const run=(field,refuse,mutate=s=>s)=>page(name,
   evaluate=>evaluate(`(${schemeBlur})(${JSON.stringify(field)},${refuse})`),
   mutate,"!!navigation.currentEntry?.getState()?.router");
  const initial=['',''],dark=['dark','dark'],light=['light','light'];
  expect(await run('modal-blur',true)).toEqual(['/',initial,initial,[]]);
  expect(await run('modal-blur',false)).toEqual(['/other',initial,dark,[]]);
  for(const field of ['keep-blur','refuse-blur']){
   expect(await run(field,false)).toEqual(['/detail',initial,light,[]]);
  }
  const early=await run('modal-blur',true,s=>once(s,'if(routeBlur.field)schemeNext??=previousScheme;else ',''));
  expect(early).toEqual(['/',dark,dark,[]]);
  const lost=await run('keep-blur',false,s=>once(s,'schemeNext??=previousScheme;','{}'));
  expect(lost).toEqual(['/detail',initial,initial,[]]);
 });
}

async function fragmentVisit(){
 const writes=[];
 const replace=history.replaceState;
 history.replaceState=function(...args){writes.push(args[2]);return replace.apply(this,args)};
 window.fetch=()=>new Promise(()=>{});
 const read=()=>[location.pathname+location.hash,navigation.currentEntry.getState().router.stack.at(-1)[5],
  get('fragment-home').textContent,navigation.entries().length];
 click('push');
 get('modal-blur').focus();
 await navigation.back().finished.catch(e=>{if(e.name!=='AbortError')throw e});
 const first=read();
 get('notice').close();
 await navigation.forward().finished;
 const forward=read();
 await navigation.back().finished;
 return [first,forward,read(),writes,pageErrors];
}
for(const name of ['blur-frag','blur-frag-release']){
 test(name+' records a fragment-only redirect on the arrived entry',async()=>{
  const run=mutate=>page(name,async(e,send)=>{
   const visits=await e(`(${fragmentVisit})()`);
   await send('Page.reload');
   await fixtureReady({evaluate:e},name,"!window.get&&!!document.querySelector('[data-testid=push]')?._press");
   const restored=await e(`[location.hash,document.querySelector('[data-testid=fragment-home]').textContent]`);
   return [visits,restored];
  },mutate,"!!navigation.currentEntry?.getState()?.router");
  const home=['/#summary','summary','summary',2];
  expect(await run()).toEqual([[home,['/detail','','summary',2],home,['/#summary'],[]],['#summary','summary']]);
  const stale=await run(s=>once(s,"||routeBlur.arrival?.redirected&&top[5]!==location.hash.slice(1)",""));
  expect(stale[0][0]).toEqual(['/','summary','summary',2]);
 });
}

blurRedirectTests(page,once);

for(const name of ['blur-whole','blur-whole-release']){
 test(name+' keeps visit IDs distinct when blur restores an earlier router',async()=>{
  const run=mutate=>page(name,e=>e(`(async()=>{
   window.fetch=()=>new Promise(()=>{});
   const read=()=>{
    const {router}=navigation.currentEntry.getState();
    return [location.pathname,get('route').textContent,router.stack.at(-1)[0],router.next];
   };
   click('push');
   const detail=read();
   get('modal-blur').focus();
   await navigation.back().finished;
   const home=read();
   click('later');
   return [detail,home,read(),get('blurred').textContent,pageErrors];
  })()`),mutate,"!!navigation.currentEntry?.getState()?.router");
  const visits=next=>[['/detail','/detail',2,3],['/','/',0,next],['/later','/later',next,next+1],'1',[]];
  expect(await run()).toEqual(visits(3));
  const reused=await run(s=>once(once(s,'if(publishing>1)return;',''),
   'function routeCommit(){publishing++;try{','function routeCommit(){publishing++;try{if(publishing>1)return;'));
  expect(reused).toEqual(visits(2));
 });
}

function trackResets(){
 window.fences=[];
 const store=Storage.prototype.setItem,post=BroadcastChannel.prototype.postMessage;
 Storage.prototype.setItem=function(key,value){
  if(key.startsWith('exact:af:'))fences.push(['store',location.pathname,JSON.parse(value)]);
  return store.apply(this,arguments);
 };
 BroadcastChannel.prototype.postMessage=function(data){
  if(this.name.startsWith('exact:af:'))fences.push(['message',location.pathname,data]);
  return post.apply(this,arguments);
 };
}
for(const suffix of ['','-release']){
 const timer='blur-timer-same'+suffix;
 test(timer+' keeps the accepted replacement even when the field restores the saved router',async()=>{
  const run=mutate=>page(timer,async e=>{
   await e(`window.fetch=()=>new Promise(()=>{});window.writes=[];window.opens=[];
    window.open=url=>{opens.push([url,location.pathname]);return null};
    const replace=history.replaceState;
    history.replaceState=function(...args){writes.push(args[2]);return replace.apply(this,args)};
    (${rejectTimer})();click('link')`);
   await fixtureReady({evaluate:e},timer,"!navigation.transition");
   return e(`[location.pathname,get('route').textContent,get('blurred').textContent,
    navigation.currentEntry.getState()?.router?.stack.at(-1)[2],writes,opens,reports,pageErrors]`);
  },mutate,"!!navigation.currentEntry?.getState()?.router",`(${singleTimer})()`);
  expect(await run()).toEqual(['/','/','1','/',['/'],[['/other','/']],1,[]]);
  const lost=await run(s=>once(s,'if(beforeRoute===','if(true||beforeRoute==='));
  expect(lost[2]).toBe('0');
  expect(lost[5]).toEqual([]);
 });
 const name='blur-guard-effects'+suffix;
 test(name+' keeps a published sign-out if clock or request dispatch throws',async()=>{
  const run=(button,mutate)=>page(name,async e=>{
   await e(`(${rejectTimer})(false);
    window.sent=[];
    window.fetch=(url,init)=>{sent.push([init.method,location.pathname]);throw new TypeError('offline')};
    click('${button}')`);
   return e(`[location.pathname,get('allowed').textContent,['home','login'].filter(get),
    get('failure').textContent,navigation.currentEntry.getState().router.stack.at(-1)[2],
    fences.map(([k,p,v])=>[k,p,v.u,v.g===navigation.currentEntry.getState().authGen]),reports,sent,pageErrors]`);
  },mutate,"document.querySelector('[data-testid=allowed]')?.textContent==='true'",
   `(${trackResets})();(${singleTimer})();window.fetch=async()=>Response.json({ok:true})`);
  const reset=[['store','/login','/login',true],['message','/login','/login',true]];
  const sent=[['POST','/login']];
  expect(await run('pause')).toEqual(['/','true',['home'],'none','/',[],0,[],[]]);
  expect(await run('sign-out')).toEqual(['/login','false',['login'],'offline','/login',reset,1,sent,[]]);
  const timer=await run('sign-out',s=>once(s,'if(beforeRoute===','if(true||beforeRoute==='));
  expect(timer).toEqual(['/login','true',['home'],'none','/login',reset,0,[],[]]);
  const failed=await run('sign-out',s=>once(s,'catch(error){queueMicrotask(','catch(error){throw error;queueMicrotask('));
  expect(failed).toEqual(['/login','true',['home'],'none','/login',reset,1,sent,[]]);
 });
}
for(const name of ['blur-guard-window','blur-guard-window-release']){
 test(name+' cancels a button’s pending window when blur resets the session',async()=>{
  const run=(kind,mutate)=>page(name,e=>e(`(()=>{
   const calls=[];
   window.open=url=>{
    calls.push(['open',url,location.pathname]);
    return {closed:false,location:{pathname:url,search:''},focus(){calls.push(['focus',location.pathname])}};
   };
   const post=BroadcastChannel.prototype.postMessage;
   BroadcastChannel.prototype.postMessage=function(data){
    if(this.name.startsWith('exact:win:'))calls.push([data.type,location.pathname]);
    else return post.apply(this,arguments);
   };
   if('${kind}'==='reuse'){click('prime');calls.length=0}
   if('${kind}'!=='normal')get('sign-out').focus();
   click('visit');
   const {authGen}=navigation.currentEntry.getState();
   return [location.pathname,Number(authGen)>0,calls,pageErrors];
  })()`),mutate,"document.querySelector('[data-testid=allowed]')?.textContent==='true'",
   'window.fetch=async()=>Response.json({ok:true})');
  for(const kind of ['new','reuse'])expect(await run(kind)).toEqual(['/login',true,[],[]]);
  expect(await run('normal')).toEqual(['/detail',false,
   [['open','/detail','/detail'],['focus','/detail'],['focus','/detail']],[]]);
  const stale=await run('reuse',s=>once(s,'if(issued!==routeAuthGen)return;',''));
  expect(stale).toEqual(['/login',true,[['focus','/login'],['nav','/login']],[]]);
 });
}
for(const name of ['blur-guard-save','blur-guard-save-release']){
 test(name+' publishes a guarded reset only if it survives the departing field',async()=>{
  const run=(field,mutate)=>page(name,e=>e(`(()=>{
   get('${field}').focus();
   click('sign-out');
   const {authGen,router}=navigation.currentEntry.getState();
   return [location.pathname,router.stack.at(-1)[2],get('decision').textContent,
    get('allowed').textContent,Number(authGen)>0,fences.map(([kind,path,p])=>[kind,path,p.u,p.g===authGen]),pageErrors];
  })()`),mutate,"document.querySelector('[data-testid=allowed]')?.textContent==='true'",
   `(${trackResets})();window.fetch=async()=>Response.json({ok:true})`);
  const published=path=>[['store',path,path,true],['message',path,path,true]];
  expect(await run('cancel')).toEqual(['/','/','restored','true',false,[],[]]);
  expect(await run('keep')).toEqual(['/login','/login','kept','false',true,published('/login'),[]]);
  const missed=await run('cancel',s=>once(s,'if(routeFenceNext){const {next}=',
   'if(routeFenceNext&&routeFenceNext!==saved.fence){const {next}='));
  expect(missed).toEqual(['/','/','restored','true',true,published('/'),[]]);
  const lost=await run('keep',s=>once(s,'published||saved.navigation','saved.navigation'));
  expect(lost).toEqual(['/login','/login','kept','false',false,[],[]]);
 });
 test(name+' advances the generation only for a reset of the live router',async()=>{
  const run=(button,mutate)=>page(name,e=>e(`(()=>{
   const read=()=>{
    const {authGen,router}=navigation.currentEntry.getState();
    return [location.pathname,router.stack.at(-1)[2],get('saved').textContent,
     ['home','detail','login','waiting'].filter(get),get('allowed').textContent,Number(authGen)>0,
     fences.map(([kind,path,p])=>[kind,path,p.u,p.g===authGen]),pageErrors];
   };
   click('${button}');
   const prepared=read();
   click('sign-out');
   return [prepared,read()];
  })()`),mutate,"document.querySelector('[data-testid=allowed]')?.textContent==='true'",
   `(${trackResets})();window.fetch=async()=>Response.json({ok:true})`);
  const published=path=>[['store',path,path,true],['message',path,path,true]];
  const reset=['/login','/login','/login',['login'],'false',true,published('/login'),[]];
  for(const button of ['prepare','prepare-visit']){
   const visit=button==='prepare-visit',path=visit?'/detail':'/';
   const saved=[path,path,'/login',visit?['home','detail']:['home'],'true',false,[],[]];
   expect(await run(button)).toEqual([saved,reset]);
  }
  const [signedOut]=await run('reset-save');
  expect(signedOut).toEqual(['/login','/login','/',['login'],'false',true,published('/login'),[]]);
  const [wrong]=await run('reset-save',s=>once(s,'n:routeTabNonce,u:routeTop()[2]',"n:routeTabNonce,u:'/'"));
  expect(wrong[6]).toEqual([['store','/login','/',true],['message','/login','/',true]]);
  const [advanced]=await run('prepare',s=>once(s,'routeFenceNext=null;}routeGuardEnforce();','void 0;}routeGuardEnforce();'));
  expect(advanced).toEqual(['/','/','/login',['home'],'true',true,published('/'),[]]);
  const [retained]=await run('prepare-visit',s=>once(s,'nav.next<=next||','nav.next<=next||false&&'));
  expect(retained[5]).toBe(true);
  expect(retained[6]).toEqual(published('/detail'));
 });
}
for(const name of ['blur-guard-button','blur-guard-button-release']){
 test(name+' publishes a same-tab reset while an earlier Back is pending',async()=>{
  const run=(arrives,mutate)=>page(name,e=>e(`(async()=>{
   const traverse=navigation.traverseTo.bind(navigation),pending=Promise.withResolvers();
   let key;
   navigation.traverseTo=destination=>{
    key=destination;
    return {committed:pending.promise,finished:pending.promise};
   };
   click('visit');
   const detail=navigation.currentEntry.key;
   click('more');
   click('back');
   const held=[location.pathname,!!get('detail'),key===detail];
   click('reset');
   const read=()=>{
    const state=navigation.currentEntry.getState();
    return [location.pathname,!!get('home'),get('allowed').textContent,state.router.stack.at(-1)[2],
     Number(state.authGen)>0,fences.map(([kind,path,p])=>[kind,path,p.u,p.g===state.authGen]),pageErrors];
   };
   const signedOut=read();
   if(${arrives}){
    const late=traverse(key);
    pending.resolve(await late.committed);
    // Replacing the stale address can abort the traversal after it commits.
    await late.finished.catch(error=>{if(error.name!=='AbortError')throw error});
   }else pending.reject(new DOMException('earlier Back refused','AbortError'));
   await pending.promise.catch(error=>{if(error.name!=='AbortError')throw error});
   return [held,signedOut,read(),navigation.currentEntry.key===detail];
  })()`),mutate,"document.querySelector('[data-testid=allowed]')?.textContent==='true'",
   `(${trackResets})();window.fetch=async()=>Response.json({ok:true})`);
  const held=['/more',true,true];
  const reset=['/',true,'false','/',true,[['store','/','/',true],['message','/','/',true]],[]];
  for(const arrives of [false,true])expect(await run(arrives)).toEqual([held,reset,reset,arrives]);
  const lost=['/more',true,'false','/more',false,[],[]];
  expect(await run(false,s=>once(s,'!routeFenceNext&&(pending||routeTarget(top))','(pending||routeTarget(top))')))
   .toEqual([held,lost,lost,false]);
 });
 test(name+' publishes sign-out once if the destination record needs a retry',async()=>{
  function signOut(refuseURL){
   const writes=[],attempts=[],store=navigation.updateCurrentEntry.bind(navigation);
   const failure=new DOMException('stamp refused','InvalidStateError'),log=console.error;
   let reports=0;
   console.error=error=>{if(error===failure)reports++;else log(error)};
   for(const method of ['pushState','replaceState']){
    const write=history[method];
    history[method]=function(...args){
     writes.push([method,args[2]]);
     if(refuseURL)throw new DOMException('refused','SecurityError');
     return write.apply(this,args);
    };
   }
   navigation.updateCurrentEntry=options=>{
    if(location.pathname==='/login'){
     attempts.push(options.state.authGen);
     if(attempts.length===1)throw failure;
    }
    return store(options);
   };
   click('sign-out');
   const state=navigation.currentEntry.getState();
   return {url:location.pathname,view:['home','login','waiting'].filter(get),allowed:get('allowed').textContent,
    route:state?.router.stack.at(-1)[2]??null,generation:state?.authGen??null,writes,attempts,reports,
    effects:fences.map(([kind,path,p])=>[kind,path,p.u,p.g]),pageErrors};
  }
  const run=(refuse,mutate)=>page(name,e=>e(`(${signOut})(${refuse})`),mutate,
   "document.querySelector('[data-testid=allowed]')?.textContent==='true'",
   `(${trackResets})();window.fetch=async()=>Response.json({ok:true})`);
  const writes=[['pushState','/login']];
  const refused={url:'/',view:['home'],allowed:'true',route:'/',generation:'0',writes,attempts:[],reports:0,effects:[],pageErrors:[]};
  expect(await run(true)).toEqual(refused);
  const accepted=await run(false),g=accepted.generation;
  expect(Number(g)).toBeGreaterThan(0);
  expect(accepted).toEqual({url:'/login',view:['login'],allowed:'false',route:'/login',generation:g,writes,
   attempts:[g,g],reports:1,effects:[['store','/login','/login',g],['message','/login','/login',g]],pageErrors:[]});
  const lost=await run(false,s=>once(s,'if(!arrived)throw error;','throw error;'));
  expect([lost.route,lost.view,lost.attempts.length,lost.effects]).toEqual([null,['home'],1,[]]);
  const stale=await run(true,s=>once(s,'if(saved?.rows&&prepared!==saved.rows)patch(r,prepared=saved.rows);',''));
  expect(stale).toEqual({...refused,view:['login'],allowed:'false'});
 });
}
for(const name of ['blur-guard','blur-guard-release','blur-guard-cold-release']){
 test(name+' publishes a guarded reset only after history accepts it',async()=>{
  const cold=name.includes('cold'),target=cold?'/redirect':'/other';
  const run=(refuse,mutate)=>page(name,async e=>{
   const before=await e(`(()=>{
    const push=history.pushState,replace=history.replaceState;
    window.fetch=()=>new Promise(()=>{});
    window.resumeWrites=()=>{history.pushState=push;history.replaceState=replace};
    if(${refuse})history.pushState=history.replaceState=()=>{throw new DOMException('refused','SecurityError')};
    window.readReset=()=>{
     const {authGen,router}=navigation.currentEntry.getState();
     return [location.pathname,get('route').textContent,router.stack.at(-1)[2],authGen,
      fences.map(([kind,path,p])=>[kind,path,p.u,p.g===authGen]),pageErrors];
    };
    get('modal-blur').focus();
    click('push');
    return readReset();
   })()`);
   if(cold)await fixtureReady({evaluate:e},name,"__exactLoaded.has('redirected')");
   const after=await e('readReset()');
   if(!refuse)return [before,after];
   return [before,after,await e("resumeWrites();click('push');readReset()")];
  },mutate,"!!navigation.currentEntry?.getState()?.router",`(${trackResets})()`);
  const clean=url=>[url,url,url,'0',[],[]],home=clean('/');
  expect(await run(true)).toEqual([home,home,clean('/detail')]);
  const [before,after]=await run(false);
  expect(Number(after[3])).toBeGreaterThan(0);
  expect(after).toEqual([target,target,target,after[3],[['store',target,target,true],['message',target,target,true]],[]]);
  expect(before).toEqual(cold?home:after);
  // A second check drops a stale generation before the next guard reads it.
  // Disable each protection alone, then both, to expose an escaped reset.
  const skipRestore=s=>once(s,(s.includes('$c.routeFenceNext=saved.fence;')?'$c.':'')+'routeFenceNext=saved.fence;','');
  const skipCheck=s=>{
   const next=(s.includes('if($c.routeFenceNext){const {next}=')?'$c.':'')+'routeFenceNext';
   return once(s,'if('+next+'){const {next}=', 'if('+next+'&&'+next+'!==saved.fence){const {next}=');
  };
  for(const seed of [skipRestore,skipCheck])expect(await run(true,seed)).toEqual([home,home,clean('/detail')]);
  const stale=await run(true,s=>skipCheck(skipRestore(s)));
  expect(stale[2][4]).toEqual([['store','/detail','/detail',true],['message','/detail','/detail',true]]);
  const early=await run(true,s=>once(s,'routeFenceBump();','routeFenceBump();routeFenceCommit();'));
  expect(early[1][4]).toHaveLength(cold?4:2);
  expect(early[1][4][0]).toEqual(['store','/','/detail',false]);
 });
}

test('a guarded release without reset receives another tab’s generation without preparing its own',async()=>{
 const name='blur-guard-reader-release';
 const run=mutate=>page(name,e=>e(`(()=>{
  const before=navigation.currentEntry.getState().authGen;
  dispatchEvent(new StorageEvent('storage',{key:null}));
  click('visit');
  const {authGen,router}=navigation.currentEntry.getState();
  return [Number(authGen)>Number(before),location.pathname,router.stack.at(-1)[2],
   ['waiting','detail','login'].filter(get),fences,pageErrors];
 })()`),mutate,"document.querySelector('[data-testid=allowed]')?.textContent==='true'",
  `(${trackResets})();window.fetch=async()=>Response.json({ok:true})`);
 const result=await run(s=>{
  expect(s).toContain('routeHolding=saved.holding;');
  expect(s.match(/routeFence(?:Next|Bump|Commit)/)?.[0]).toBeUndefined();
  return s;
 });
 expect(result).toEqual([true,'/detail','/detail',['waiting'],[],[]]);
 const stale=await run(s=>once(s,"if(e.key===null){routeFenceSync(null,'/',true);return;}","if(e.key===null)return;"));
 expect(stale).toEqual([false,'/detail','/detail',['detail'],[],[]]);
});

test('a refused reset keeps the settled guard and the next redirect depth',async()=>{
 function visit(after){
  const {pushState,replaceState}=history;
  if(after)history.pushState=history.replaceState=()=>{throw new DOMException('refused','SecurityError')};
  const read=()=>[location.pathname,navigation.currentEntry.getState().router.stack.length,
   ['home','waiting','detail','login'].filter(get),pageErrors];
  get('sign-out').focus();
  click('visit');
  const first=read();
  if(!after)return first;
  Object.assign(history,{pushState,replaceState});
  click(after);
  return [first,read()];
 }
 const run=(after,mutate)=>page('blur-guard-session',e=>e(`(${visit})(${JSON.stringify(after)})`),mutate,
  "document.querySelector('[data-testid=allowed]')?.textContent==='true'",
  "window.fetch=async()=>Response.json({ok:true})");
 const home=['/',1,['home'],[]],detail=['/detail',2,['home','detail'],[]];
 expect(await run('visit')).toEqual([home,detail]);
 expect(await run('leave')).toEqual([home,['/login',1,['login'],[]]]);
 expect(await run('')).toEqual(['/detail',2,['waiting'],[]]);
 expect(await run('',s=>once(s,'routeFenceNext||!g[3].every','!g[3].every'))).toEqual(detail);
 const held=await run('leave',s=>once(s,'routeHolding=saved.holding;',''));
 expect(held).toEqual([home,['/login',2,['home','login'],[]]]);
});

function modeOnBlur(refuse){
 const state=()=>[document.body.dataset.exactMode,getComputedStyle(get('reader')).rowGap];
 const push=history.pushState;
 let atPush;
 history.pushState=function(...args){
  atPush=state();
  if(refuse)throw new DOMException('refused','SecurityError');
  return push.apply(this,args);
 };
 get('modal-blur').focus();
 click('push');
 const result=[location.pathname,atPush,state()];
 // A later turn reads the live counter even if rollback repaired the rendered text.
 if(refuse)click('list');
 return [...result,get('blurred').textContent,pageErrors];
}
for(const name of ['blur-mode','blur-mode-release']){
 test(name+' holds the window mode and slot edits until history accepts',async()=>{
  const run=(refuse,mutate)=>page(name,evaluate=>evaluate(`(${modeOnBlur})(${refuse})`),
   mutate,"!!navigation.currentEntry?.getState()?.router");
  const compact=['density=compact','4px'], roomy=['density=roomy','8px'];
  expect(await run(false)).toEqual(['/other',compact,roomy,'1',[]]);
  expect(await run(true)).toEqual(['/',compact,compact,'0',[]]);
  const early=await run(true,s=>once(s,'if(!routeBlur.field)publishMode(mode);','publishMode(mode);'));
  expect(early).toEqual(['/',roomy,roomy,'0',[]]);
  const saved=await run(true,s=>once(s,'if(routeBlur.field)joinMode(mode);else ',''));
  expect(saved).toEqual(['/',compact,compact,'1',[]]);
 });
}

function modeAxes(refuse){
 const read=()=>[document.body.dataset.exactMode,get('pin').dataset.exactMode];
 const revision=()=>document.body.sessionHost?.frame().at.applied??0;
 const initial=revision(),push=history.pushState;
 let atPush;
 history.pushState=function(...args){
  atPush=read();
  if(refuse)throw new DOMException('refused','SecurityError');
  return push.apply(this,args);
 };
 get('modal-blur').focus();
 click('push');
 const after=read(),applied=revision();
 click(refuse?'list':'other');
 return [atPush,after,applied-initial,revision()-applied,pageErrors];
}
for(const name of ['blur-mode-axes','blur-mode-axes-release']){
 test(name+' joins independent axis assignments and records the final view once',async()=>{
  const run=(refuse,mutate)=>page(name,evaluate=>evaluate(`(${modeAxes})(${refuse})`),
   mutate,"!!navigation.currentEntry?.getState()?.router");
  const before=['tone=soft density=compact','tone=soft density=roomy'];
  const final=['tone=strong density=roomy','tone=strong density=compact'];
  expect(await run(false)).toEqual([before,final,name.endsWith('-release')?0:1,0,[]]);
  expect(await run(true)).toEqual([before,before,0,0,[]]);
  const lost=await run(false,s=>once(s,'Object.assign(p.word??=[],mode.word)','p.word=mode.word'));
  expect(lost[1]).toEqual(['tone=soft density=roomy','tone=soft density=compact']);
  if(name==='blur-mode-axes'){
   const stale=await run(false,s=>once(s,'mode.present??=present','mode.present=present'));
   expect(stale[3]).toBe(1);
  }
 });
}

function readRevisions(refuse){
 const revision=()=>document.body.sessionHost.frame().at.applied;
 const before=revision(),push=history.pushState;
 let atPush;
 history.pushState=function(...args){
  atPush=revision()-before;
  if(refuse)throw new DOMException('refused','SecurityError');
  return push.apply(this,args);
 };
 get('modal-blur').focus();
 click('push');
 const after=revision();
 click(refuse?'list':'other');
 return [atPush,after-before,revision()-after,pageErrors];
}
test('only the final accepted view advances the development revision',async()=>{
 const run=(refuse,mutate)=>page('blur-timer',e=>e(`(${readRevisions})(${refuse})`),
  mutate,"!!navigation.currentEntry?.getState()?.router",`(${singleTimer})();`);
 expect(await run(false)).toEqual([0,1,0,[]]);
 expect(await run(true)).toEqual([0,0,0,[]]);
 const nested=await run(true,s=>once(s,'hostCommit();if(routeBlur.field)return;','hostCommit();'));
 expect(nested).toEqual([1,1,1,[]]);
 const stale=await run(false,s=>once(s,
  'hostCommit();if(routeBlur.field)return;const stamp=JSON.stringify(prepared);',
  'const stamp=JSON.stringify(prepared);hostCommit();if(routeBlur.field)return;'));
 expect(stale).toEqual([0,1,1,[]]);
});
async function modeBack(once){
 click('push');
 const writes=[];
 const read=()=>[location.pathname,get('route').textContent,navigation.currentEntry.getState().router.stack.at(-1)[2],
  document.body.dataset.exactMode,get('pin').dataset.exactMode,get('blurred').textContent];
 const before=read();
 const replace=history.replaceState;
 history.replaceState=function(...args){
  writes.push(args[2]);
  if(!once||writes.length===1)throw new DOMException('refused','SecurityError');
  return replace.apply(this,args);
 };
 get('modal-blur').focus();
 await navigation.back().finished.catch(e=>{if(e.name!=='AbortError')throw e});
 const arrived=read();
 await navigation.forward().finished;
 return [before,arrived,read(),writes,pageErrors];
}
for(const name of ['blur-mode-axes','blur-mode-axes-release']){
 test(name+' restores pinned rows without writing history again on refused Back',async()=>{
  const run=(single,mutate)=>page(name,e=>e(`(${modeBack})(${single})`),
   mutate,"!!navigation.currentEntry?.getState()?.router");
  const view=path=>[path,path,path,'tone=strong density=compact','tone=strong density=roomy','0'];
  const detail=view('/detail'), home=view('/');
  for(const single of [false,true]){
   expect(await run(single)).toEqual([detail,home,detail,['/other'],[]]);
  }
  const repeated=await run(true,s=>once(s,'putBack(saved);','putBack(saved);if(mode.dirty){prepared=view();commitView();}'));
  expect(repeated).toEqual([detail,detail,detail,['/other','/detail'],[]]);
 });
}

async function moduleBlur(name,field,refuse=false,mutate=s=>s){
 return page(name,async evaluate=>{
  const loads=await evaluate(`(()=>{
   window.loads=[];
   window.fetch=()=>new Promise(()=>{});
   if(${refuse})history.pushState=()=>{throw new DOMException('refused','SecurityError')};
   const field=${JSON.stringify(field)};
   if(field)get(field).focus();
   click('push');
   return loads;
  })()`);
  if(loads.length)await fixtureReady({evaluate},name,"get('answer').textContent!==''||pageErrors.length");
  return evaluate("[location.pathname,loads,get('answer').textContent,pageErrors]");
 },s=>once(mutate(s),'function $appLoad(){','function $appLoad(){loads.push(location.pathname);'),
 "!!navigation.currentEntry?.getState()?.router");
}
for(const name of ['blur-module','blur-module-release']){
 test(name+' releases a cold module job once for the accepted key',async()=>{
  const received=['/detail',['/detail'],'answer received',[]];
  expect(await moduleBlur(name,null)).toEqual(received);
  const same=await moduleBlur(name,'modal-blur');
  const refused=await moduleBlur(name,'refuse-blur');
  expect([same,refused]).toEqual([['/other',['/other'],'answer received',[]],received]);
  expect(await moduleBlur(name,'change-blur')).toEqual(['/detail',['/detail'],'latest received',[]]);
  expect(await moduleBlur(name,'cancel-blur')).toEqual(['/detail',[],'',[]]);
  expect(await moduleBlur(name,'modal-blur',true)).toEqual(['/',[],'',[]]);
  const lost=await moduleBlur(name,'modal-blur',false,s=>once(s,'$appPending=saved.jobs.concat($appPending);',''));
  expect(lost).toEqual(['/other',[],'',[]]);
  const dropped=await moduleBlur(name,'refuse-blur',false,s=>once(s,'$appPending=saved.jobs;','$appPending=[];'));
  expect(dropped).toEqual(['/detail',[],'',[]]);
  const obsolete=await moduleBlur(name,'change-blur',false,s=>once(s,'if(!prom&&(hidden||','if(false&&(hidden||'));
  expect(obsolete).toEqual(['/detail',['/detail','/detail'],'latest received',[]]);
 });
}

async function warmRead(evaluate){
 await evaluate("click('push')");
 await fixtureReady({evaluate},'warm module',"get('answer').textContent==='answer received'");
 return evaluate(`(async()=>{
  await navigation.back().finished;
  const rejected=[],end=Promise.withResolvers();
  // Chromium reports unhandled promises from a turn in order.
  const marker=Error('end of turn');
  addEventListener('unhandledrejection',event=>{
   event.preventDefault();
   if(event.reason===marker)end.resolve();else rejected.push(event.reason.message);
  });
  history.pushState=()=>{throw new DOMException('refused','SecurityError')};
  get('change-blur').focus();
  click('push');
  Promise.reject(marker);
  await end.promise;
  return [location.pathname,get('answer').textContent,window.attempts,rejected,pageErrors];
 })()`);
}
for(const name of ['blur-module','blur-module-release']){
 test(name+' observes a rejected warm read discarded by a refused push',async()=>{
  const run=mutate=>page(name,warmRead,s=>once(mutate(s),'const out=fn(...args);',
    "attempts.push(args[0]);const out=Promise.reject(Error('discarded read'));"),
   "!!navigation.currentEntry?.getState()?.router","window.attempts=[];");
  expect(await run(s=>s)).toEqual(['/','answer received',['latest'],[],[]]);
  const escaped=await run(s=>once(s,'Promise.allSettled($appPending.map(([,,,,promise])=>promise));',''));
  expect(escaped).toEqual(['/','answer received',['latest'],['discarded read'],[]]);
 });
}

async function persistedBlur(evaluate,send){
 const saved=await evaluate(`(()=>{
  const writes=[];
  const set=Storage.prototype.setItem;
  Storage.prototype.setItem=function(key,value){
   if(key.startsWith('exact:persist:'))writes.push([key.split(':').at(-1),value]);
   return set.call(this,key,value);
  };
  history.pushState=()=>{throw new DOMException('refused','SecurityError')};
  get('modal-blur').focus();
  click('push');
  return [location.pathname,writes,pageErrors];
 })()`);
 await send('Page.reload');
 await fixtureReady({evaluate},'restored draft',`!window.get&&!!document.querySelector('[data-testid=push]')?.onclick`);
 const reloaded=await evaluate(`(()=>{
  const field=id=>document.querySelector('[data-testid='+id+']');
  const counts=[field('pushed').textContent,field('blurred').textContent];
  field('modal-blur').focus();
  field('push').click();
  const stored={};
  for(const key of Object.keys(localStorage))if(key.startsWith('exact:persist:')){
   stored[key.split(':').at(-1)]=localStorage.getItem(key);
  }
  return [counts,location.pathname,stored,pageErrors];
 })()`);
 return [saved,...reloaded];
}
for(const name of ['blur-persist','blur-persist-release']){
 test(name+' saves neither edit when the browser refuses a redirect',async()=>{
  // The early write seed also releases the POST. A reply could overwrite storage before reload.
  const run=mutate=>page(name,persistedBlur,mutate,"!!document.querySelector('[data-testid=push]')?.onclick",
   "window.fetch=()=>new Promise(()=>{});");
  expect(await run(s=>s)).toEqual([['/',[],[]],['0','0'],'/other',{pushed:'1',blurred:'1'},[]]);
  const early=await run(s=>once(s,'if(!routeBlur.field){','if(true){'));
  expect(early).toEqual([['/',[['pushed','1'],['blurred','1']],[]],['1','1'],'/other',{pushed:'2',blurred:'2'},[]]);
 });
}

function countUnowned(source){
 const owner=source.includes('$c.acceptedScope')?'$c.':'';
 return once(source,'function cacheRefuse(){',`
  window.unowned=()=>[${owner}bindingCache,${owner}regionCache].map((cache,i)=>
   [...cache.keys()].filter(key=>!cacheRefs.has((i?'r|':'b|')+key)).length);
  function cacheRefuse(){`);
}
async function popOnBlur(evaluate){
 return evaluate(`(()=>{
  const rows=[];
  for(let i=1;i<=64;i++){
   get('modal-blur').focus();
   click('push');
   if(i===8||i===64)rows.push([i,location.pathname,get('route').textContent,get('blurred').textContent,unowned()]);
  }
  return [rows,pageErrors];
 })()`);
}
for(const name of ['blur-pop','blur-pop-release']){
 const run=mutate=>page(name,popOnBlur,source=>countUnowned(mutate(source)),"!!navigation.currentEntry?.getState()?.router");
 test(name+' retires entries owned only by the interrupted visit',async()=>{
  const rows=n=>[n,'/','/',String(n),[0,0]];
  expect(await run(s=>s)).toEqual([[rows(8),rows(64)],[]]);
  const [leaked,errors]=await run(s=>once(s,'(routeBlur.undo.via??=[]).push(seen);',''));
  expect(errors).toEqual([]);
  expect(leaked.map(([n])=>n)).toEqual([8,64]);
  for(const [n,path,route,count,sizes] of leaked){
   expect([path,route,count]).toEqual(['/','/',String(n)]);
   expect(sizes.every(size=>size>=n)).toBe(true);
  }
 });
}

// A failed commit can replace records without changing the size of either cache.
function trackBlurWrites(html) {
 const owner=html.includes('$c.acceptedScope')?'$c.':'';
 return once(html,'function cacheRefuse(){',`
    window.beforePush=()=>{
      const scope=${owner}acceptedScope;
      const saved=[${owner}bindingCache,${owner}regionCache].map(cache=>[cache,new Map(cache)]);
      window.restored=()=>[
        scope===${owner}acceptedScope,
        ...saved.map(([cache,old])=>cache.size===old.size&&[...old].every(([key,value])=>cache.get(key)===value))
      ];
    };
    function cacheRefuse(){`);
}
async function refocusOnRefusal(){
 const field=get('modal-blur'),writes=[],posts=[];
 window.fetch=()=>{posts.push(location.pathname);return new Promise(()=>{})};
 click('push');
 field.focus();
 const replace=history.replaceState;
 history.replaceState=function(...args){
  writes.push(args[2]);
  if(writes.length===1){
   field.focus();
   throw new DOMException('refused','SecurityError');
  }
  return replace.apply(this,args);
 };
 await navigation.back().committed;
 return [location.pathname,get('route').textContent,get('blurred').textContent,writes,posts,
  document.activeElement?.dataset.testid??null,navigation.canGoForward,pageErrors];
}
async function syntheticBlur(refuse){
 const input=get('modal-blur'),posted=[],writes=[];
 window.fetch=()=>{posted.push(location.pathname);return new Promise(()=>{})};
 const push=history.pushState;
 history.pushState=function(...args){
  writes.push([args[2],get('blurred').textContent]);
  if(refuse)throw new DOMException('push refused','SecurityError');
  return push.apply(this,args);
 };
 input.focus();
 input.addEventListener('blur',()=>input.dispatchEvent(new FocusEvent('blur')),{capture:true,once:true});
 click('push');
 const accepted=get('blurred').textContent;
 await Promise.resolve();
 return [accepted,get('blurred').textContent,writes,posted,location.pathname,pageErrors];
}
for(const name of ['blur','blur-release','blur-plain','blur-plain-release']){
 test(name+' skips a second blur when a refused Back redirect restores focus',async()=>{
  const run=mutate=>page(name,e=>e(`(${refocusOnRefusal})()`),mutate,
   "!!navigation.currentEntry?.getState()?.router");
  expect(await run()).toEqual(['/','/','0',['/other'],[],'modal-blur',true,[]]);
  const repeated=await run(s=>once(s,'if(arrival?.retry)return;',''));
  expect(repeated).toEqual(['/other','/other','1',['/other','/other'],['/other'],'dialog-field',true,[]]);
 });
 test(name+' defers a synthetic blur on the departing field to its own turn',async()=>{
  const run=(refuse,mutate)=>page(name,e=>e(`(${syntheticBlur})(${refuse})`),mutate,
   "!!navigation.currentEntry?.getState()?.router");
  const single=['/other','1'];
  expect(await run(false)).toEqual(['1','2',[single],['/other','/other'],'/other',[]]);
  expect(await run(true)).toEqual(['0','0',[single,single],[],'/',[]]);
  const mixed=await run(false,s=>once(s,'e.isTrusted?routeFieldEvent(e,run):run(e)','routeFieldEvent(e,run)'));
  expect(mixed).toEqual(['2','2',[['/other','2']],['/other'],'/other',[]]);
 });
}
async function duringBlur(kind,from) {
 const rollback=kind.startsWith('rollback');
 const start=navigation.currentEntry.key;
 const frame=()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)));
 const field=get('draft-0');
 if(field){
  field.value='preserved';
  field.dispatchEvent(new InputEvent('input',{bubbles:true,data:field.value}));
 }
 if(from){
  click(from);
  await frame();
 }
 const departure=navigation.currentEntry;
 const input=get('modal-blur');
 let blurs=0;
 if(from)input.addEventListener('blur',()=>blurs++);
 const writes=[],requests=[];
 const fetch=window.fetch;
 window.fetch=function(url,options){
  if(url!=='https://draft.example/save')return fetch.call(this,url,options);
  requests.push([options.method,location.pathname,writes.length]);
  return new Promise(()=>{});
 };
 let modals=0;
 const show=HTMLDialogElement.prototype.showModal;
 HTMLDialogElement.prototype.showModal=function(){modals++;return show.call(this)};
 for(const method of ['pushState','replaceState']){
  const write=history[method];
  history[method]=function(...args){
   writes.push([method,args[2],get('route').textContent,modals]);
   if(rollback)throw new DOMException('history write rejected','SecurityError');
   return write.apply(this,args);
  };
 }
 if(kind==='interrupt')get('modal-blur').addEventListener('blur',()=>click('list'),{once:true,capture:true});
 if(kind==='reentry'){
  navigation.addEventListener('currententrychange',function blur(event){
   if(event.navigationType!=='push')return;
   navigation.removeEventListener('currententrychange',blur);
   get('modal-blur').focus();
   get('modal-blur').blur();
  });
 }else if(kind!=='rollback-push')get(kind==='refuse'?'refuse-blur':'modal-blur').focus();
 if(rollback)window.beforePush?.();
 if(from){
  try{await navigation.back().finished}
  catch(error){if(error.name!=='AbortError')throw error}
 }else click('push');
 await frame();
 const result={writes:writes.slice(),requests:requests.slice(),modals,errors:pageErrors};
 if(rollback){
  result.open=get('notice').open;
  if(window.restored)result.restored=restored();
 }
 const route=()=>[location.pathname,get('route').textContent,navigation.currentEntry.getState().router.stack.at(-1)[2]];
 result.route=route();
 result.blurred=get('blurred').textContent;
 if(kind==='refuse'){
  for(const id of ['other','list','back']){click(id);await frame()}
 }
 if(kind==='refuse'||rollback){
  const input=get('draft-0');
  result.draft=input&&!input.closest('[inert]')?input.value:null;
 }
 if(from){
  get('notice').close();
  await frame();
  result.journey=[];
  if(navigation.canGoForward){
   const arrived=navigation.currentEntry;
   if(arrived.key!==start||arrived.key===departure.key)throw Error('Back did not retain the arrived entry');
   for(const [direction,entry] of [['forward',departure],['back',arrived]]){
    await navigation[direction]().finished;
    await frame();
    if(navigation.currentEntry.id!==entry.id)throw Error(direction+' changed the history entry');
    if(direction==='forward'&&document.activeElement!==input)throw Error('Forward lost field focus');
    result.journey.push({route:route(),blurs,accepted:get('blurred').textContent,
     writes:writes.length,requests:requests.length,modals});
   }
  }
 }
 return result;
}
// Forward refocuses the departing field. Leaving that visit again can deliver a new blur.
function stopAt(route,blurs,accepted,writes=1){
 return {route,blurs,accepted:String(accepted),writes,requests:accepted,modals:accepted};
}
function runBlur(name,kind,mutate=s=>s,from){
 return page(name,evaluate=>evaluate(`(${duringBlur})(${JSON.stringify(kind)},${JSON.stringify(from)})`),
  html=>mutate(kind.startsWith('rollback')&&!from&&html.includes('function cacheTrack(')?trackBlurWrites(html):html), "!!navigation.currentEntry?.getState()?.router");
}
function skipArrivalRetry(source){
 return once(source,"if(result!=='CommitRefused'||!arrival.redirected||routeBlur.arrival!==arrival)return result;","return result;");
}
function paintOnBlur(field){
 const push=history.pushState;
 const read=()=>[0,1].map(i=>[get('title-'+i).textContent,get('label-'+i).textContent]);
 const attempted=[];
 history.pushState=()=>{attempted.push(read());throw new DOMException('refused','SecurityError')};
 get(field).focus();
 click('push');
 const restored=read();
 history.pushState=push;
 get(field).focus();
 click('push');
 return [attempted,restored,read(),location.pathname,pageErrors];
}
for(const name of ['blur-leaf','blur-leaf-release']){
 const run=(field,mutate)=>page(name,evaluate=>evaluate(`(${paintOnBlur})(${JSON.stringify(field)})`),mutate,
  "!!navigation.currentEntry?.getState()?.router","window.fetch=()=>new Promise(()=>{});");
 const original=[['initial','original'],['initial','original']];
 const outer=[['kept','outer'],['kept','outer']];
 const changed=[['kept','changed'],['kept','changed']];
 test(name+' paints both actions under reused parents and restores both on refusal',async()=>{
  expect(await run('modal-blur')).toEqual([[changed],original,changed,'/other',[]]);
  const stale=await run('modal-blur',s=>once(s,'cacheUndo?.push([patch,group,[node._row]]);',''));
  expect(stale).toEqual([[changed],changed,changed,'/other',[]]);
  const lost=await run('modal-blur',s=>once(s,'for(const [node,row]of leafPaint)pending.set(node,row);',''));
  expect(lost).toEqual([[outer],original,outer,'/other',[]]);
 });
 test(name+' a refused blur preserves the outer action’s pending text',async()=>{
  expect(await run('refuse-blur')).toEqual([[outer],original,outer,'/detail',[]]);
  const lost=await run('refuse-blur',s=>once(s,'leafPaint=pending;',''));
  expect(lost).toEqual([[original],original,original,'/detail',[]]);
 });
}
for(const name of ['blur-viewport','blur-viewport-release']){
 test(name+' rolls back a refused resize and replays the sample on the next turn',async()=>{
  const run=mutate=>page(name,async(evaluate,send)=>{
   const before=await evaluate("Number(get('width').textContent)");
   const width=before+83;
   await evaluate(`window.refuseWidth=${width}`);
   await send('Emulation.setDeviceMetricsOverride',{width,height:750,deviceScaleFactor:1,mobile:false});
   await fixtureReady({evaluate},name,"!!window.attemptedWidth");
   const restored=await evaluate("[attemptedWidth,Number(get('width').textContent),location.pathname]");
   await evaluate("click('push')");
   const next=await evaluate("[Number(get('width').textContent),location.pathname,pageErrors]");
   return {before,width,restored,next};
  },s=>once(mutate(s),'routePaint();const old=published',`routePaint();
   if(window.refuseWidth===innerWidth){
    window.refuseWidth=null;
    window.attemptedWidth=Number(get('width').textContent);
    throw Error('refused viewport sample');
   }
   const old=published`),"!!navigation.currentEntry?.getState()?.router");
  const {before,width,restored,next}=await run(s=>s);
  expect(restored).toEqual([width,before,'/']);
  expect(next).toEqual([width,'/detail',[]]);
  const leaked=await run(s=>once(s,'if(saved?.rows&&prepared!==saved.rows)','if(false)'));
  expect(leaked.restored).toEqual([leaked.width,leaked.width,'/']);
 });
 for(const [kind,destination] of [['rollback','/other'],['rollback-push','/detail']]){
  test(name+' restores the retained list when history refuses '+destination,async()=>{
   const result=await runBlur(name,kind);
   expect(result).toEqual({route:['/','/','/'],draft:'preserved',restored:[true,true,true],errors:[],
    writes:[['pushState',destination,destination,0]],blurred:'0',requests:[],modals:0,open:false});
   const repainted=await runBlur(name,kind,s=>once(s,'putBack(saved);',
    'putBack(saved);prepared=view();commitView();'));
   expect(repainted).toEqual({...result,restored:[false,true,true]});
  });
 }
}
for(const name of ['blur-plain','blur-plain-release']){
 test(name+' queues unrelated actions even without a covered region',async()=>{
  const run=(kind,mutate)=>runBlur(name,kind,mutate);
  const push=['pushState','/detail','/detail',0], redirect=['pushState','/other','/other',0];
  const visit={route:['/other','/other','/other'],blurred:'1',modals:1,errors:[]};
  expect(await run('reentry')).toEqual({...visit,writes:[push,redirect],requests:[['POST','/other',2]]});
  expect(await run('interrupt')).toEqual({...visit,route:['/detail','/detail','/detail'],
   writes:[redirect,['pushState','/detail','/detail',1]],requests:[['POST','/other',1]]});
  expect(await run('rollback')).toEqual({route:['/','/','/'],writes:[redirect],blurred:'0',requests:[],
   modals:0,errors:[],open:false,draft:null});
  const mixed=await run('reentry',s=>once(s,'if(publishing&&!routeBlur.enter){queueMicrotask(()=>turn(body));return;}',''));
  expect(mixed).toEqual({...visit,route:['/detail','/detail','/other'],blurred:'0',
   writes:[push],requests:[['POST','/detail',1]]});
 });
}
async function ordinaryDialog(evaluate){
 await evaluate(`{
  const show=HTMLDialogElement.prototype.showModal;
  HTMLDialogElement.prototype.showModal=function(){
   show.call(this);
   window.landing=duringOpen();
   throw Error('opening failed');
  };
  click('second-open');
 }`);
 return evaluate("[get('second').open,get('focused').textContent,landing,pageErrors]");
}
for(const name of ['blur-dialog','blur-dialog-release','blur-button','blur-button-release']){
 test(name+' rolls back a button dialog when opening it throws',async()=>{
  const run=mutate=>page(name,ordinaryDialog,source=>{
   if(name.startsWith('blur-button')){
    expect(source).not.toContain('function openBrowserDialog(');
    expect(source).not.toContain('let browserCommands;');
   }
   return once(mutate(source),'function land(){','window.duringOpen=land;function land(){');
  },"!!navigation.currentEntry?.getState()?.router");
  expect(await run(s=>s)).toEqual([false,'0','Queued',[]]);
  expect(await run(s=>once(s,'try{closeDialogs(_d);}','try{}'))).toEqual([true,'0','Queued',[]]);
  const early=await run(s=>once(s,"if(dialogBusy){queueMicrotask(land);return 'Queued';}",""));
  expect(early).toEqual([false,'0','Accepted',[]]);
 });
}
for(const name of ['blur-dialog','blur-dialog-release','blur-forwarded','blur-forwarded-release']){
 test(name+' holds a dialog-only blur until the enclosing push succeeds',async()=>{
  const push=['pushState','/detail','/detail',0];
  const visit={route:['/detail','/detail','/detail'],writes:[push],blurred:'1',
   requests:[['POST','/detail',1]],modals:1,errors:[]};
  expect(await runBlur(name,'redirect',source=>{
   if(name.startsWith('blur-forwarded'))expect(source).toContain('$f[0](');
   return source;
  })).toEqual(visit);
  const rollback=await runBlur(name,'rollback');
  expect(rollback).toEqual({route:['/','/','/'],writes:[push],blurred:'0',requests:[],modals:0,
   errors:[],open:false,restored:[true,true,true],draft:'preserved'});
  const early=await runBlur(name,'redirect',s=>once(s,'if(previous&&routeBlur.field)previous.push(...commands);else ',''));
  expect(early).toEqual({...visit,writes:[['pushState','/detail','/detail',1]]});
 });
}
async function interceptedLink(refuse){
 const writes=[], requests=[];
 window.fetch=()=>{requests.push(location.pathname);return new Promise(()=>{})};
 const replace=history.replaceState;
 history.replaceState=function(...args){
  writes.push(args[2]);
  if(refuse)throw new DOMException('refused','SecurityError');
  return replace.apply(this,args);
 };
 get('modal-blur').focus();
 click('link');
 await new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)));
 const current=navigation.currentEntry;
 return [location.pathname,get('route').textContent,current.getState()?.router?.stack.at(-1)[2]??null,
  get('blurred').textContent,writes,requests,get('notice').open,pageErrors];
}
for(const name of ['blur-link','blur-link-release']){
 test(name+' settles an intercepted link even if blur returns to the departure',async()=>{
  const run=(refuse,mutate)=>page(name,evaluate=>evaluate(`(${interceptedLink})(${refuse})`),
   mutate,"!!navigation.currentEntry?.getState()?.router");
  expect(await run(false)).toEqual(['/','/','/','1',['/'],['/'],true,[]]);
  expect(await run(true)).toEqual(['/detail','/detail','/detail','0',['/'],[],false,[]]);
  const stale=await run(false,s=>once(s,"||routeBlur.arrival)&&",")&&"));
  expect(stale).toEqual(['/detail','/',null,'1',[],['/detail'],true,[]]);
 });
}
for(const name of ['blur-shell','blur-shell-release']){
 test(name+' settles refused Back through the authored navigation handler',async()=>{
  const back=mutate=>runBlur(name,'rollback',mutate,'push');
  const result=await back();
  const home=['/','/','/'],detail=['/detail','/detail','/detail'];
  expect(result).toEqual({route:home,writes:[['replaceState','/other','/other',0]],
   requests:[],modals:0,errors:[],open:false,blurred:'0',draft:'preserved',journey:[stopAt(detail,1,0),stopAt(home,2,0,2)]});
  const lost=await back(skipArrivalRetry);
  expect(lost.route).toEqual(['/','/detail','/']);
 });
}
for(const name of ['blur','blur-release','blur-instance','blur-instance-release']){
 const flat=name.startsWith('blur-instance');
 const run=(kind,mutate)=>runBlur(name,kind,mutate);
 const push=['pushState','/detail','/detail',0], redirect=['pushState','/other','/other',0];
 const visit={route:['/other','/other','/other'],blurred:'1',requests:[['POST','/other',1]],modals:1,errors:[]};
 const refused={route:['/detail','/detail','/detail'],writes:[push],blurred:'0',requests:[],modals:0,draft:'preserved',errors:[]};
 const rollback={...refused,open:false,route:['/','/','/'],writes:[redirect],restored:[true,true,true]};
 test(name+' keeps the owner of a refused blur and defers unrelated input',async()=>{
  expect(await run('refuse')).toEqual(refused);
  expect(await run('reentry')).toEqual({...visit,writes:[push,redirect],requests:[['POST','/other',2]]});
 });
 test(name+' releases the request and modal after a successful history call',async()=>{
  expect(await run('redirect')).toEqual({...visit,writes:[redirect]});
  const back=mutate=>runBlur(name,'redirect',mutate,'push');
  expect(await back()).toEqual({...visit,writes:[['replaceState','/other','/other',0]],
   journey:[stopAt(refused.route,1,1),stopAt(visit.route,2,2)]});
  const pushed=await back(s=>once(s,"history[push?'pushState':'replaceState']","history.pushState"));
  expect(pushed).toEqual({...visit,writes:[redirect],journey:[]});
  expect(await run('rollback')).toEqual(rollback);
  const stale=await run('rollback',s=>once(s,'if(saved?.rows&&prepared!==saved.rows)','if(false)'));
  expect(stale).toEqual({...rollback,route:['/','/other','/'],blurred:'1',draft:flat?'preserved':null});
 });
 test(name+' replaces the arrived address even when blur reselects the departing tab',async()=>{
  const back=mutate=>runBlur(name,'redirect',mutate,'other');
  const expected={...visit,writes:[['replaceState','/other','/other',0]],journey:[stopAt(visit.route,1,1),stopAt(visit.route,1,1)]};
  expect(await back()).toEqual(expected);
  const stale=await back(s=>once(s,"||routeBlur.arrival)&&",")&&"));
  const wrong=['/','/other','/'];
  expect(stale).toEqual({...expected,route:wrong,writes:[],requests:[['POST','/',0]],journey:[stopAt(visit.route,1,1,0),stopAt(wrong,2,2,0)]});
 });
 test(name+' settles the arrived entry when history refuses a blur redirect during Back',async()=>{
  const back=mutate=>runBlur(name,'rollback',mutate,'push');
  const expected={...refused,open:false,route:rollback.route,writes:[['replaceState','/other','/other',0]],
   journey:[stopAt(refused.route,1,0),stopAt(rollback.route,2,0,2)]};
  expect(await back()).toEqual(expected);
  const stale=await back(skipArrivalRetry);
  const wrong=['/','/detail','/'];
  expect(stale).toEqual({...expected,route:wrong,draft:flat?'preserved':null,journey:[stopAt(refused.route,1,0),stopAt(wrong,2,0,2)]});
 });
 test(name+' detects discarded owners and premature effects',async()=>{
  const lost=await run('refuse',s=>once(s,s.includes('$c.routeSeen')?'else $c.routeSeen=seen;':'else routeSeen=seen;',''));
  expect(lost).toEqual({...refused,draft:''});
  const early=await run('redirect',s=>once(s,'if(previous&&routeBlur.field)previous.push(...commands);else ',''));
  expect(early).toEqual({...visit,writes:[['pushState','/other','/other',1]]});
  const leaking=await run('rollback',s=>once(s,'if(!routeBlur.field){','if(true){'));
  expect(leaking).toEqual({...rollback,requests:[['POST','/',0]]});
  const unrelated=await run('reentry',s=>once(s,'routeBlur.field!==e.target','!publishing'));
  expect(unrelated).toEqual({...visit,writes:[push],route:['/detail','/other','/other'],requests:[['POST','/detail',1]]});
 });
 test(name+' detects lost outer and inner undo records and early retirement',async()=>{
  for(const mutation of ['cacheUndo=routeBlur.undo;','for(const op of cacheUndo)routeBlur.undo.push(op)']){
   const lost=await run('rollback',s=>once(s,mutation,''));
   expect(lost).toEqual({...rollback,restored:[true,false,flat]});
  }
  const early=await run('rollback',s=>once(s,'if(!routeBlur.undo){scopeRetire(','{scopeRetire('));
  expect(early).toEqual({...rollback,restored:[false,true,true]});
 });
}

async function signedZero(evaluate){return evaluate(`(()=>{if(get('equal').textContent!=='true')throw Error('Contract zero equality changed');const signs=[get('sign').textContent];click('flip');signs.push(get('sign').textContent);click('flip');signs.push(get('sign').textContent);return signs;})()`)}
const wantedZero=['-Infinity|-Infinity|-Infinity','Infinity|Infinity|Infinity','-Infinity|-Infinity|-Infinity'];
test('scalar, list and record derive caches distinguish both signs of zero',async()=>{
 expect(await page('zero',signedZero)).toEqual(wantedZero);
});
async function signedSlot(evaluate){return evaluate(`(()=>{const signs=[get('sign').textContent];click('positive');signs.push(get('sign').textContent);click('negative');signs.push(get('sign').textContent);return signs;})()`)}
test('owned slot versions distinguish both signs of zero',async()=>{
 expect(await page('zero-slot',signedSlot)).toEqual(['-Infinity','Infinity','-Infinity']);
});
test('folding zero signs fails the same derive and slot outcome checks',async()=>{
 const mutate=s=>once(s,'Object.is(a,b)','(a===b)');
 expect(await page('zero',signedZero,mutate)).not.toEqual(wantedZero);
 expect(await page('zero-slot',signedSlot,mutate)).not.toEqual(['-Infinity','Infinity','-Infinity']);
});

test('covered retirement invalidates cached enclosing rows before equal reinsertion',async()=>{
 expect(await coveredModes('covered-nested')).toEqual(retiredDrafts);
});

test('retaining a cached ancestor fails the same covered reinsertion check',async()=>{
 expect(await coveredModes('covered-nested',s=>once(s,"next.entries.delete('b|'+id);",'void 0;'))).toEqual([['edited0','edited1'],['edited0','edited1']]);
});

});
