import {test,expect} from 'bun:test';
import {mkdtempSync,mkdirSync,readFileSync,rmSync,writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady,webPublisher} from './support/browser.mjs';
const root=resolve(import.meta.dir,'../..');

// A virtual clock and frame queue: `advance(at)` runs each due callback in order, `wake(at)`
// runs only the callbacks already due when a late wake arrives, and `frame(at)` presents one frame.
const injected=`addEventListener('error', e => { self.clockError ??= e.error; });
let now=0,serial=0;const queue=new Map(),frames=new Map();globalThis.exactClock={now:()=>now,set:(f,delay)=>{const id=++serial;queue.set(id,{f,at:now+delay});return id;},clear:id=>queue.delete(id)};
globalThis.requestAnimationFrame=f=>{frames.set(++serial,f);return serial;};globalThis.cancelAnimationFrame=id=>frames.delete(id);
globalThis.advance=at=>{for(;;){const next=[...queue].filter(([,x])=>x.at<=at).sort((a,b)=>a[1].at-b[1].at||a[0]-b[0])[0];if(!next)break;now=next[1].at;queue.delete(next[0]);next[1].f();}now=at;};
globalThis.wake=at=>{now=at;for(const [id,x] of [...queue].filter(([,x])=>x.at<=at).sort((a,b)=>a[1].at-b[1].at||a[0]-b[0])){if(queue.delete(id))x.f();}};
globalThis.frame=at=>{advance(at);const due=[...frames.values()];frames.clear();for(const f of due)f(at);};`;

const app=JSON.stringify({name:'timers',id:'com.example.timers',app:{id:'com.example.timers',name:'timers'}});
const page=(def,uses)=>`component App\n  view\n    column\n${uses.map(l=>`      Use(label="${l}")\n`).join('')}\n${def}`;

const cases={
  // Two `every(100)` instances woken late at 450 ms keep the page clock's beat, as inline does.
  wake:[`component Use\n  props\n    label: string\n  state n = 0\n  action tick\n    n = n + 1\n  task beat mount\n    every(100, tick)\n  view\n    text \`\${label} \${n}\` testId=label\n`,
    ['wake(450)','advance(450)','read()','advance(500)','read()'],'["a 4","a 5"]'],
  // A new key re-arms `after(ms)` with the delay the turn wrote, and a zero delay refuses the turn.
  rekey:[`component Use\n  props\n    label: string\n  state key = 0\n  state ms = 100\n  state rings = 0\n  action ring\n    rings = rings + 1\n  action later\n    key = 1\n    ms = 250\n  action never\n    key = 2\n    ms = 0\n  task t key=key\n    after(ms, ring)\n  view\n    column\n      button "later" press=later testId=\`\${label}-later\`\n      button "never" press=never testId=\`\${label}-never\`\n      text \`\${label} \${key} \${rings}\` testId=label\n`,
    ['advance(30)','press("a-later")','advance(60)','press("a-never")','read()','advance(279)','read()','advance(280)','read()'],'["a 1 0","a 1 0","a 1 1"]'],
  // `every(frame)` follows presented frames, and a retired page stops every task.
  frames:[`component Use\n  props\n    label: string\n  state frames = 0\n  state beats = 0\n  action spin\n    frames = frames + 1\n  action beat\n    beats = beats + 1\n  task f mount\n    every(frame, spin)\n  task b mount\n    every(100, beat)\n  view\n    text \`\${label} \${frames} \${beats}\` testId=label\n`,
    ['frame(10)','advance(100)','read()','retire()','advance(500)','frame(510)','read()'],'["a 1 1","a 1 1"]'],
};

const helpers="const a=document.querySelector('[data-testid=a]');globalThis.read=()=>out.push(a.textContent);globalThis.press=id=>document.querySelector(`[data-testid=${id}]`).click();globalThis.retire=()=>{dispatchEvent(new PageTransitionEvent('pagehide'));document.body.remove();};";

async function withClock(check) {
  const dir=mkdtempSync(resolve(tmpdir(),'exact-component-timers-'));let browser,server,html='';
  try{
    const build=(name,source)=>{const at=resolve(dir,name);mkdirSync(at);writeFileSync(resolve(at,'app.json'),app);writeFileSync(resolve(at,'app.contract'),source);
      const out=Bun.spawnSync([webPublisher(process.env.EXACT_BIN),'--static-web','build',at,'--out',resolve(at,'site'),'--json'],{cwd:root,stdout:'pipe',stderr:'pipe'});
      expect(out.exitCode,out.stdout.toString()+out.stderr.toString()).toBe(0);return readFileSync(resolve(at,'site/index.html'),'utf8');};
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});
    browser=await cdpBrowser();
    const run=async(page,steps,id="a")=>{html=page;const {targetId,sessionId}=await browser.page();const call=(m,p)=>browser.cdp.send(m,p,sessionId);
      const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression:'if(self.clockError) throw self.clockError; '+expression,returnByValue:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
      try{await call('Page.enable');await call('Page.addScriptToEvaluateOnNewDocument',{source:injected});await call('Page.navigate',{url:server.url.href});
        await fixtureReady({evaluate},'component timers',`!!document.querySelector('[data-testid=${id}]')`);
        return await evaluate(`globalThis.out=[];${helpers}${steps.join(';')};JSON.stringify(out)`);
      }finally{await browser.cdp.send('Target.closeTarget',{targetId});}};
    await check(build,run);
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
}

for(const [name,[def,steps,expected]] of Object.entries(cases))test(`shared component tasks match inline execution in Chrome: ${name}`,()=>withClock(async(build,run)=>{
    const shared=build(name+'-shared',page(def,['a','b'])),inline=build(name+'-inline',page(def,['a']));
    expect(shared,name+': two uses share the def').toContain('function _c0(');
    expect(inline,name+': one use inlines the def').not.toContain('function _c0(');
    const traces=[await run(shared,steps),await run(inline,steps)];
    expect(traces[0],name+': shared and inline differ').toBe(traces[1]);
    expect(traces[1],name).toBe(expected);
}),120000);

test('a keyed card owns its hint deadline in Chrome',()=>withClock(async(build,run)=>{
  const source=readFileSync(resolve(root,'contract/cli/tests/compiled_components/keyed_card.contract'),'utf8');
  const html=build('card',source);
  const trace=await run(html,[
    "const hint=()=>out.push(document.querySelector('[data-testid=hint]').textContent)",
    'advance(1000)','press("switch")',
    'advance(2000)','press("switch")',
    'advance(3000)','hint()','press("edit")','hint()',
    'advance(4000)','press("invalid")','hint()',
    'advance(4999)','hint()',
    'advance(5000)','hint()','press("switch")','hint()',
    'advance(8000)','hint()',
  ],'hint');
  expect(JSON.parse(trace)).toEqual([
    'first Hidden','second Hidden','second Hidden','second Hidden',
    'second A','second Hidden','second B',
  ]);
}),120000);

// The first script of a page rendered for each request keeps a row until one of its inputs changes.
// The inputs of a shared component's rows include the props, actions and children it receives.
const requested=`routes nav:
  home "/" render=build
  item "/item/:id" render=request
component App:
  state n = 0
  state got = ""
  action add:
    n = n + 1
  action pick(value: string):
    got = \`\${got}\${value};\`
  view:
    column:
      link "Home" href="/"
      button "Add" press=add testId="add"
      text got testId="got"
      if top(nav).name == "item":
        text top(nav).params.id
        Rows(value=\`\${n}\`, pick=pick)
        Rows(value="x", pick=pick)
        for value in [\`v\${n}\`] key=0:
          Choose(pick=pick(value))
        Choose(pick=pick("fixed"))
        for name in ["c", "d"] key=name:
          Framed():
            text \`\${name}\${n}\` testId="shown"
        Framed():
          text "e" testId="shown"
component Rows(value: string, pick: action(string)):
  view:
    column:
      for row in ["a", "b"] key=row:
        button \`\${row}\${value}\` press=pick(\`\${row}\${value}\`) testId="shown"
component Choose(pick: action):
  view:
    button "Choose" press=pick testId="choose"
component Framed:
  slot
  view:
    column:
      children
`;

for(const mode of ['release','development'])test(`shared components on a ${mode} page rendered for each request follow their caller`,async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-component-request-')),site=resolve(dir,'site');let browser,server;
  try{
    writeFileSync(resolve(dir,'app.json'),app);writeFileSync(resolve(dir,'app.contract'),requested);
    const out=Bun.spawnSync([webPublisher(process.env.EXACT_BIN),'--static-web','build',dir,'--out',site,'--json',...(mode==='development'?['--dev']:[])],{cwd:root,stdout:'pipe',stderr:'pipe'});
    expect(out.exitCode,out.stdout.toString()+out.stderr.toString()).toBe(0);
    server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:request=>{const {pathname}=new URL(request.url);
      return new Response(Bun.file(resolve(site,pathname==='/item/q'?'routes/1.html':pathname.slice(1))));}});
    browser=await cdpBrowser();
    const {sessionId}=await browser.page(),call=(m,p)=>browser.cdp.send(m,p,sessionId);
    const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
    const read=()=>evaluate(`['shown','got'].map(id=>[...document.querySelectorAll('[data-testid='+id+']')].map(node=>node.textContent).join(' '))`);
    const press=(id,index=0)=>evaluate(`document.querySelectorAll('[data-testid=${id}]')[${index}].click()`);
    await call('Page.enable');await call('Page.navigate',{url:new URL('/item/q',server.url).href});
    await fixtureReady({evaluate},'requested page',"document.readyState==='complete'&&!!document.querySelector('[data-testid=add]')");
    expect(await read()).toEqual(['a0 b0 ax bx c0 d0 e','']);
    await press('add');
    expect(await read()).toEqual(['a1 b1 ax bx c1 d1 e','']);
    await press('add');await press('shown',1);await press('shown',2);
    await press('choose');await press('choose',1);
    expect(await read()).toEqual(['a2 b2 ax bx c2 d2 e','b2;ax;v2;fixed;']);
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);
