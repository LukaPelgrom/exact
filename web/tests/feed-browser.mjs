import {compareFrame} from './comparison.mjs';
import {Recorder} from './recorder.mjs';
import {fixtureReady,fixtureDeadlineMs} from './support/browser.mjs';
import {sample,sampleSeed} from './browser-sample.mjs';
import {createServer} from 'node:http';
import {mkdir} from 'node:fs/promises';
// The same generated schedules and comparison run the control and every mutant.
export function feedTests({test,expect,tab,site,connection}) {
  const timing={program:0,setup:0,drive:0,cleanup:0};
  const phase=(before)=>Object.fromEntries(Object.keys(timing).map(k=>[k,Math.round(timing[k]-before[k])]));
  const ids=['count','pending','failed','error','list','extra-count','extra-pending','extra-failed','extra-error'];
  function response(ticket,outcome,keys=0) {
    if(outcome===8)return {status:200,body:"[]"};
    if(outcome===0){const rows=[['a','b','c'],['a','a','b'],['a','b','a'],['a','a','a']][keys].map((id,i)=>({id,title:`Answer ${ticket}.${i}`}));if(ticket%2)rows.reverse();return {status:200,body:JSON.stringify(rows)};}
    if(outcome<3)return {status:outcome===1?503:200,body:outcome===1?'unavailable':'invalid json'};
    return {kind:['Network','Timeout','Refused','Status','Decode'][outcome-3],message:'scheduled failure',status:outcome===6?503:200,body:outcome===7?'invalid json':''};
  }
  async function compare(schedule,mutate=s=>s,development=false) {
    const started=performance.now();
    const scenario=Array.isArray(schedule)?null:schedule;
    const saves=scenario?.kind==='saves';
    const payload=scenario?await(await fetch(`${site()}/${saves?'__saves':'__product'}?${Buffer.from(JSON.stringify(scenario)).toString('hex')}`)).json():null;
    if(scenario){if(saves&&scenario.case.startsWith('equal-depth-')&&Number(scenario.case.split('-').at(-1))>=1){expect(payload.html).toBeNull();expect(payload.findings[0].id).toBe('web.input-invalid');expect(payload.findings[0].message).toStartWith('`option<option<?>>` holds');return;}if(saves&&(scenario.case===''&&scenario.assign&&scenario.count*scenario.sends>1)){expect(payload.html).toBeNull();expect(payload.findings[0].id).toBe('web.static-required');expect(payload.findings[0].message).toStartWith('An action cannot send and assign the same mutation (`saved0`)');return;}expect(payload.findings,scenario.name).toEqual([]);schedule=payload.steps??scenario.steps;}
    const expected=payload?.expected??await(await fetch(`${site()}/__feed?${Buffer.from(JSON.stringify(schedule)).toString('hex')}`)).json();
    const original=payload?.html??await(await fetch(`${site()}/${development?'feed-development':'feed'}`)).text();
    timing.program+=performance.now()-started;const prepared=performance.now();
    const html=mutate(original);
    if(mutate.seed){mutate.applied=html!==original;expect(html,mutate.seed).not.toBe(original);}
    let requests=[],aborts=[],requestSerial=0;const networkTickets=new Map();let networkSerial=0;const recorder=new Recorder(),recorded=new Set();
    const textIds=saves?payload.ids:ids;
    const held=new Map();
    const server=createServer((request,res)=>{
      const url=new URL(request.url,'http://localhost');
      if(url.pathname==='/'){res.setHeader('Content-Type','text/html');res.end(html.replaceAll('https://feed.example',origin));return;}
      const index=saves?Number(request.headers['x-exact-test-ticket'])-1:requestSerial++;
      const received={ticket:index+1,method:request.method,url:`https://feed.example${url.pathname}${url.search}`,body:''};
      let requestBody=[];
      request.on('data',chunk=>requestBody.push(chunk));
      request.on('end',()=>{received.body=Buffer.concat(requestBody).toString();if(saves){received.headers=Object.entries(request.headers).filter(([name])=>!['x-exact-test-ticket','host','connection','content-length','accept-encoding','accept-language','origin','referer','user-agent','sec-fetch-site','sec-fetch-mode','sec-fetch-dest','priority'].includes(name)&&!name.startsWith('sec-ch-ua')&&!(request.method==='GET'&&['cache-control','pragma'].includes(name)));received.bytes=[...Buffer.concat(requestBody)];received.ended=true;}const record=()=>{requests[index]=received;recorded.add(index);recorder.changed();};recorder.record(record,scenario?.slowRecorder);});
      let ended=false;
      res.on('close',()=>{if(!ended)held.delete(index);});
      held.set(index,reply=>{ended=true;res.statusCode=reply.status??200;res.setHeader('Cache-Control',scenario?.name.endsWith('word8')?'public, max-age=3600':'no-store');let body=reply.body??'';if(scenario?.name.endsWith('word8')&&reply.status===200){const rows=JSON.parse(body);body=JSON.stringify(rows.map(row=>({...row,requestCount:index+1})));}res.end(body);});
    });
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const origin=`http://127.0.0.1:${server.address().port}`;
    const page=await tab();
    async function waitFor(expression,label) {
      await fixtureReady(page, `${scenario?.name??'feed'}: ${label}`, expression);
    }
    await page.call('Page.addScriptToEvaluateOnNewDocument',{source:`self.feedFaults=new Map();self.fetchOptions=[];self.feedCounters=[];self.beforeStyles=null;self.fetchFrames=[];self.exactClock=0;self.exactClockNow=()=>exactClock;const fetchOriginal=fetch;self.fetch=(...args)=>{if(!beforeStyles){const n=document.querySelector('[data-testid=count]');const c=getComputedStyle(n);self.beforeStyles=[c.width,c.fontSize,c.display];}fetchOptions.push(${saves}?{cache:args[1]?.cache??null,redirect:args[1]?.redirect??null,credentials:args[1]?.credentials??null}:args[1]?.cache??null);if(${saves})fetchFrames.push({url:args[0],body:args[1]?.body||'',method:args[1]?.method,captured:document.querySelector('[data-testid=captured]')?.textContent,pending:document.querySelector('[data-testid=saved0-pending]')?.textContent,value:document.querySelector('[data-testid=saved0-value]')?.textContent});if(${saves})args[1]={...args[1],headers:[...(args[1]?.headers||[]),['X-Exact-Test-Ticket',String(fetchOptions.length)]]};const testTicket=fetchOptions.length;return fetchOriginal(...args).catch(error=>{if(${saves})throw new DOMException('scheduled failure',error.name);throw error;}).then(async response=>{try{const body=await response.clone().json();if(body[0]?.requestCount)feedCounters.push(body[0].requestCount);}catch{}const key=${saves}?testTicket:new URL(response.url).pathname,kind=feedFaults.get(key);feedFaults.delete(key);if(kind)throw new DOMException('scheduled failure',kind);return response;});};`});
    let at=0, total=0, aborted=[], failNetwork=new Set(),neutralDirection='none';
    const differences=[];
    const sorted=x=>JSON.stringify(x,(_,v)=>v&&typeof v==='object'&&!Array.isArray(v)?Object.fromEntries(Object.entries(v).sort()):v);
    function equal(actual,expected,label){if(sorted(actual)!==sorted(expected))differences.push(`${label}: actual=${JSON.stringify(actual)} expected=${JSON.stringify(expected)}`);}

    const listener=async m=>{
      if(m.sessionId!==page.sessionId)return;
      if(m.method==='Network.requestWillBeSent'&&m.params.request.url.startsWith(origin+'/')&&m.params.request.url!==origin+'/'){
        const ticket=saves?Number(m.params.request.headers['X-Exact-Test-Ticket']??m.params.request.headers['x-exact-test-ticket']):++networkSerial;
        networkTickets.set(m.params.requestId,ticket);
      }
      if(m.method==='Network.loadingFailed'&&m.params.canceled&&networkTickets.has(m.params.requestId)){
        aborts.push(networkTickets.get(m.params.requestId));recorder.changed();
      }
      if(m.method==='Runtime.exceptionThrown'){differences.push(JSON.stringify(m.params));return;}if(m.method!=='Fetch.requestPaused')return;
      const {requestId}=m.params;
      const key=saves?Number(m.params.request.headers['X-Exact-Test-Ticket']??m.params.request.headers['x-exact-test-ticket']):m.params.request.url;const fail=failNetwork.delete(key);
      await page.call(fail?'Fetch.failRequest':'Fetch.continueRequest',fail?{requestId,errorReason:'ConnectionFailed'}:{requestId});
    };
    connection().listeners.add(listener);
    await page.call('Network.enable');
    await page.call('Fetch.enable',{patterns:[{urlPattern:'*/feed',requestStage:'Response'},{urlPattern:'*/extra',requestStage:'Response'},...(saves?[{urlPattern:'*/notes*',requestStage:'Response'}]:[])]});
    async function check(verdict, copiedTicket) {
      const target=structuredClone(expected[at++]);
      if(copiedTicket!==undefined){
        // Native receives a capability issued by another construction of the same
        // session. The page receives a plain object with copied ticket metadata.
        expect(target.verdict).toBe('StaleGeneration');
        expect(target.deliveries).toEqual([{ticket:copiedTicket,verdict:'StaleGeneration'}]);
        target.verdict=target.deliveries[0].verdict='UnknownCapability';
      }
      // The platform spells a neutral selection direction; preserve every offset
      // and explicit direction, and project only the engine's neutral value.
      if(saves&&target.input.selection[2]==='none')target.input.selection[2]=neutralDirection;
      const released=target.released.length;total+=released;
      // Inline activation, press and delivery finish issuance before this checkpoint.
      if(saves&&payload.automatic)await waitFor(`document.body.exact.work.length===${released}&&document.querySelector('[data-testid=landed]').textContent===${JSON.stringify(target.texts.landed)}`,'page schedules mutation progress');
      const issued=await page.evaluate('document.body.exact.work.length');
      if(issued!==released)throw new Error(`work count at frame ${at-1}: ${issued} != ${released}; ${differences.join('\n')}`);
      // Requests are observed by the server; cancellation is Chrome's network verdict.
      if(!scenario?.skipRecorder)await recorder.wait(()=>recorded.size>=total&&aborts.length>=aborted.length+target.cancelled.length,
        `carrier abort/request count: ${JSON.stringify({schedule,total,target})}`);
      aborted.push(...target.cancelled);
      await waitFor(`document.body.exact.deliveries.length===${target.deliveries.length}`,'carrier completion verdict count');
      const allWork=expected.slice(0,at).flatMap(f=>f.released);
      const received=saves?requests.map(({ended,bytes,...r})=>({...r,headers:r.headers.map(([k,v])=>[k.toLowerCase(),v]).sort()})):requests;
      equal(received,allWork.map(({forced,...w})=>saves?({...w,headers:w.headers.map(([k,v])=>[k.toLowerCase(),v]).sort()}):w),'server requests');
      if(saves)equal(requests.map(r=>r.bytes),allWork.map(w=>[...Buffer.from(w.body)]),'server body bytes');
      equal(await page.evaluate('fetchOptions'),expected.slice(0,at).flatMap(f=>f.released).map(w=>saves?{cache:w.method!=='GET'?null:w.forced?'reload':'default',redirect:'error',credentials:'omit'}:w.forced?'reload':'default'),'fetch cache');
      if(scenario&&!saves){const styles=await page.evaluate(`(()=>{const c=getComputedStyle(document.querySelector('[data-testid=count]'));return [c.width,c.fontSize,c.display]})()`);equal(styles,await page.evaluate('beforeStyles'),'computed style');}
      if(scenario?.name.endsWith('word8'))equal(await page.evaluate('feedCounters'),at===1?[]:[1],'cacheable body request counter');
      expect([...aborts].sort((a,b)=>a-b),`carrier abort identities ${JSON.stringify(schedule)}`).toEqual([...aborted].sort((a,b)=>a-b));
      const actual=await page.evaluate(`(()=>{const x=document.body.exact;return {verdict:${JSON.stringify(verdict)},released:x.work.splice(0),cancelled:x.cancelled.splice(0),deliveries:x.deliveries.splice(0).map(({ticket,verdict})=>({ticket,verdict})),texts:Object.fromEntries([...${JSON.stringify(textIds)}.map(id=>[id,document.querySelector('[data-testid="'+id+'"]').textContent]),...(${saves}?[...document.querySelectorAll('[data-testid^=row-]')].map(n=>[n.dataset.testid,n.textContent]):[])])}})()`);
      if(saves){const hooks=await page.evaluate('fetchFrames');equal(hooks.map(h=>({method:h.method,url:h.url.replace(origin,'https://feed.example'),body:h.body})),allWork.map(w=>({method:w.method,url:w.url,body:w.body})),'ordered fetch initiation');for(const [i,w] of allWork.entries()){if(w.method==='GET'&&i>0){const frame=expected.slice(0,at).find(f=>f.released.some(r=>r.ticket===w.ticket));equal(hooks[i]?.value,frame.texts['saved0-value'],'refresh sees committed value');equal(hooks[i]?.pending,frame.texts['saved0-pending'],'refresh sees committed status');}}}
      if(saves)Object.assign(actual,await page.evaluate(`(()=>{const n=document.querySelector('[data-testid=title]');return {input:{value:n.value,selection:[n.selectionStart,n.selectionEnd,n.selectionDirection]},focus:document.activeElement?.dataset.testid??null}})()`));
      // work is a drain; keep an independent issued count in the test.

      if(development)actual.released=actual.released.map(({headers,...request})=>request);
      for(const w of actual.released)w.url=w.url.replace(origin,'https://feed.example');
      if(saves)for(const key of Object.keys(actual.texts))if(key.endsWith('message'))actual.texts[key]=actual.texts[key].replaceAll(origin,'https://feed.example');
      // Compare records by value; map key order is immaterial.
      try { compareFrame(actual,target,`frame ${at-1}`); } catch(error) { differences.push(`${error}: ${error.fields}; actual=${JSON.stringify(error.actual)} expected=${JSON.stringify(error.expected)}`); }
      expect(await page.evaluate(`(()=>{const old=self.feedRows||new Map(),rows=new Map(Array.from(document.querySelectorAll('[data-testid^="row-"]'),n=>[n.dataset.k,n]));self.feedRows=rows;return [...rows].every(([key,n])=>!old.has(key)||old.get(key)===n)})()`),'retained row keys preserve DOM identity').toBe(true);
    }
    timing.setup+=performance.now()-prepared;const driving=performance.now();
    try {
      await page.navigate(`${origin}/`);
      if(saves)neutralDirection=await page.evaluate(`(()=>{const n=document.createElement('input');n.value='sample';n.setSelectionRange(0,0,'none');return n.selectionDirection})()`);
      if(saves&&!payload.automatic)await page.evaluate('document.body.exact.deferLanding=true');
      await check('Accepted');
      for(let step of schedule) {
        if(step.action==='latest'){
          const suffix=step.resource===0?'/feed':'/extra';
          const work=expected.slice(0,at).flatMap(f=>f.released).filter(w=>w.url.endsWith(suffix)).at(-1);
          step=work?{action:'reply',ticket:work.ticket-1,outcome:step.outcome}:{action:'drop'};
        }
        let verdict='Accepted',copiedTicket;
        if(saves&&step.action==='press'){
          verdict=await page.evaluate(`(()=>{document.querySelector('[data-testid=${step.id}]').click();return document.body.exact.verdict})()`);
        } else if(saves&&step.action==='unhandled'){
          await page.evaluate(`document.querySelector('[data-testid=unhandled]').focus()`);await page.call('Input.insertText',{text:step.value});
          expect(await page.evaluate(`document.querySelector('[data-testid=unhandled]').value`)).toBe(step.value);
        } else if(saves&&step.action==='input'){
          verdict=await page.evaluate(`(()=>{const n=document.querySelector('[data-testid=title]');n.focus();n.value=${JSON.stringify(step.value)};n.setSelectionRange(...${JSON.stringify(step.selection)});n.dispatchEvent(new InputEvent('beforeinput',{bubbles:true,inputType:'insertText'}));n.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertText'}));return document.body.exact.verdict;})()`);
        } else if(saves&&step.action==='composition'){
          verdict=await page.evaluate(`(()=>{const n=document.querySelector('[data-testid=title]');n.focus();const s=${JSON.stringify(step)};if(s.event==='marked'){n.value=s.value;n.dispatchEvent(new InputEvent('input',{bubbles:true,isComposing:true,data:s.value}));}else if(s.event==='trailing')n.dispatchEvent(new InputEvent('input',{bubbles:true}));else{if(s.event==='compositionend')n.value=s.value;n.dispatchEvent(new CompositionEvent(s.event,{bubbles:true,data:s.cancelled?'':s.value}));}return document.body.exact.verdict})()`);
        } else if(saves&&step.action==='hold'){
          await page.evaluate(`self.heldPress=document.querySelector('[data-testid=${step.id}]').onclick`);
        } else if(saves&&step.action==='held'){
          verdict=await page.evaluate('heldPress({stopPropagation(){}})');
        } else if(saves&&step.action==='land'){
          verdict=await page.evaluate('document.body.exact.land()');
        } else if(saves&&step.action==='pagehide'){
          verdict=await page.evaluate('(()=>{dispatchEvent(new PageTransitionEvent("pagehide",{persisted:false}));return document.body.exact.verdict})()');
        } else if(saves&&step.action==='waiting'){
          verdict=await page.evaluate('document.body.exact.wait()');
        } else if(saves&&step.action==='clock'){
          verdict=await page.evaluate(`(()=>{exactClock=${step.ms};return document.body.exact.verdict})()`);
        } else if(['refresh','refreshextra','toggle'].includes(step.action)) {
          await page.evaluate(`document.querySelector('[data-testid="${step.action==='refreshextra'?'refresh-extra':step.action}"]').click()`);
        } else if(step.action==='reply') {
          const reply=saves?step.reply:response(step.ticket,step.outcome,scenario?.keys??0);
          const pending=await page.evaluate(`document.body.exact.status(${step.ticket})`);
          if(pending==='Pending'&&held.has(step.ticket)&&(saves||step.outcome<=8)) {
            const delivered=await page.evaluate('document.body.exact.deliveries.length');
            const finish=held.get(step.ticket);held.delete(step.ticket);
            if((!saves&&(step.outcome===4||step.outcome===5))||(saves&&['Timeout','Refused'].includes(reply.kind)))await page.evaluate(`feedFaults.set(${saves?step.ticket+1:JSON.stringify(new URL(expected.slice(0,at).flatMap(f=>f.released)[step.ticket].url).pathname)},${JSON.stringify((saves?reply.kind==='Timeout':step.outcome===4)?'TimeoutError':'AbortError')})`);
            if(saves?reply.kind==='Network':step.outcome===3)failNetwork.add(saves?step.ticket+1:expected.slice(0,at).flatMap(f=>f.released)[step.ticket].url.replace('https://feed.example',origin));finish(reply);
            await waitFor(`document.body.exact.deliveries.some(d=>d.ticket===${step.ticket+1})`,'reply through carrier');
            verdict=await page.evaluate(`document.body.exact.deliveries.find(d=>d.ticket===${step.ticket+1}).verdict`);
          } else {
            verdict=await page.evaluate(`document.body.exact.deliver(document.body.exact.capabilities[${step.ticket}],${JSON.stringify(reply)})`);
          }
        } else if(step.action==='foreign'||step.action==='otherconstruction') {
          const foreign=step.action==='foreign';
          const result=await page.evaluate(`(()=>{
            const x=document.body.exact, metadata={...x.capabilities[0]};
            if(${foreign})metadata.session='foreign';
            return {ticket:metadata.ticket,verdict:x.deliver(metadata,${JSON.stringify(response(0,0))})};
          })()`);
          verdict=result.verdict;
          if(!foreign)copiedTicket=result.ticket;
        } else verdict='Dropped';
        await check(verdict,copiedTicket);
      }
      if(differences.length)throw new Error(differences.join('\n'));
    } finally {
      timing.drive+=performance.now()-driving;const cleaning=performance.now();
      connection().listeners.delete(listener);
      await page.close();
      for(const finish of held.values())finish({status:503,body:'closed'});
      server.closeAllConnections();
      await new Promise(resolve=>server.close(resolve));
      timing.cleanup+=performance.now()-cleaning;
    }
  }
  async function generated(bound) {
    return (await(await fetch(`${site()}/feed-schedules`)).json()).filter(s=>s.length<=bound);
  }
  test('feed blocking generated schedules agree with the engine',async()=>{
    const schedules=await generated(1),start=performance.now();
    for(const schedule of schedules)await compare(schedule);
    console.info(`feed blocking: ${schedules.length} schedules, ${schedules.reduce((n,s)=>n+s.length+1,0)} steps, ${performance.now()-start} ms`);
  },30000);
  test('feed widened product blocking comparison',async()=>{
    const product=await(await fetch(`${site()}/feed-product`)).json();
    // Closed blocking rule: one non-default axis, plus both gate declaration orders; words 0,1,2,3,6,7,8.
    const selected=product.filter(s=>([s.keys,s.gate,s.nesting,s.style,s.gated===1?0:1].filter(Boolean).length<=1||(s.keys===0&&s.nesting===0&&s.style===0))&&[0,1,2,3,6,7,8].includes(Number(s.name.split('word')[1])));
    const start=performance.now(),failures=[];
    for(const scenario of selected){try{await compare(scenario);}catch(e){failures.push({name:scenario.name,error:String(e)});}}
    console.info(`feed product: ${product.length} schedules, ${product.reduce((n,s)=>n+s.steps.length+1,0)} checkpoints; blocking ${selected.length} in ${performance.now()-start} ms`);
    expect(failures).toEqual([]);
  },120000);
  test('feed reverse declaration gate generated witness',async()=>{
    const product=await(await fetch(`${site()}/feed-product`)).json();
    await compare(product.find(s=>s.keys===0&&s.gate===1&&s.nesting===0&&s.style===0&&s.gated===0&&s.name.endsWith('word0')));
  });
  test('feed relative-style generated witness',async()=>{
    const product=await(await fetch(`${site()}/feed-product`)).json();
    await compare(product.find(s=>s.keys===0&&s.gate===0&&s.nesting===0&&s.style===1&&s.gated===1&&s.name.endsWith('word0')));
  });
  const widenedSeeds=[
    ['row-ordinal',{keys:1},s=>s.replace("return emit(v,id+':'+ordinal)","return emit(v,id)"),undefined],
    ['gate-fixed-point',{gate:1,gated:0},s=>s.replace('}while(changed);','}while(false);'),'frame 0'],
    ['combined-gate',{gate:3,word:2},s=>s.replace('(s0?(!resources[0].pending):s0)','false'),'work count'],
    // A gate that reads resource state is published with the guarded turn, which runs the gates after its body.
    ['completion-gates',{gate:1},s=>s.replace('body();gates();','body();'),'work count'],
    ['completion-failure-gates',{gate:2,word:1},s=>s.replace('body();gates();','body();'),'work count'],
    ['closed-gate',{word:6},s=>s.replace('if(!resource.gate())return;',''),'work count'],
    ['closed-gate-refresh',{gate:4,word:6},s=>s.replace('if(!resource.gate())return;resource.pending=true;','resource.pending=true;'),'frame 1'],
    ['cache-reload',{word:8},s=>s.replace("cache:forced?'reload':'default'","cache:'default'"),'carrier abort/request count'],
    ['numeric-style',{},s=>s.replace('style:"width:100px;"','style:"width:100;"'),'computed style'],
    ['relative-style',{style:1},s=>s.replace('style:"font-size:1rem;"','style:"font-size:1rempx;"'),'computed style'],
  ];
  for(const [name,choices,mutate,refusal] of widenedSeeds)test(`feed seeded widened ${name}`,async()=>{
    const product=await(await fetch(`${site()}/feed-product`)).json();
    const values={keys:0,gate:0,nesting:0,style:0,gated:1,word:0,...choices};
    const scenario=product.find(s=>Object.entries(values).every(([k,v])=>k==='word'?s.name.endsWith('word'+v):s[k]===v));
    expect(scenario,name).toBeDefined();mutate.seed=name;
    await expect(compare(scenario,mutate),name).rejects.toThrow(refusal);
    expect(mutate.applied,name+' mutates the emitted artifact').toBe(true);
    console.info(`feed seed refused: ${name} ${scenario.name}`);
    await compare(scenario);
  },fixtureDeadlineMs*2);
  test.skipIf(!process.env.EXACT_WEB_FEED_HOURLY)('feed hourly widened product',async()=>{
    const before={...timing};const all=await(await fetch(`${site()}/feed-product`)).json(),product=sample(all,128),start=performance.now(),failures=[];console.info(`feed program sample seed=${sampleSeed}: ${product.length}/${all.length}`);
    for(const scenario of product){try{await compare(scenario);}catch(e){failures.push({name:scenario.name,error:String(e)});}}
    console.info(`feed product hourly: ${product.length} schedules, ${product.reduce((n,s)=>n+s.steps.length+1,0)} checkpoints in ${performance.now()-start} ms`);
    if(failures.length){await mkdir('target',{recursive:true});await Bun.write('target/webrt-product-failures.json',JSON.stringify(failures));}
    console.info(`product failures: ${failures.length}; details: target/webrt-product-failures.json`);
    console.info(`feed timing ms: ${JSON.stringify(phase(before))}`);
    expect(failures.length).toBe(0);
  },3600000);
  test('feed foreign sessions and copied ticket metadata leave the issued reply pending',async()=>{
    const steps=[{action:'foreign'},{action:'otherconstruction'},{action:'reply',ticket:0,outcome:0}];
    for(const development of [false,true]){
      await compare(steps,undefined,development);
      const seed=html=>{
        const lookup='const entry=book.get(capability);';
        expect(html.split(lookup)).toHaveLength(2);
        return html.replace(lookup,"const entry=book.get(capabilities.find(c=>c.ticket===capability.ticket));");
      };
      await expect(compare(steps,seed,development)).rejects.toThrow(/frame 2:.*"verdict":"Accepted".*"verdict":"UnknownCapability"/s);
    }
  });
  test('feed forced requests match the engine on first ask, waking and refresh',async()=>{
    await compare([{action:'toggle'},{action:'toggle'},{action:'toggle'},{action:'refresh'}]);
  });
  test('feed seeded forced request modes are refused',async()=>{
    const schedule=[{action:'toggle'},{action:'toggle'},{action:'toggle'}];
    await compare(schedule);
    for(const [name,mutate] of [
      ['waking-default',s=>s.replace('ask(index,before===false)','ask(index)')],
      ['first-reload',s=>s.replace("cache:forced?'reload':'default'","cache:'reload'")],
    ]) {
      mutate.seed=name;
      await expect(compare(schedule,mutate),name).rejects.toThrow('fetch cache');
      expect(mutate.applied,name+' mutates the emitted artifact').toBe(true);
      console.info(`feed seed refused: ${name}`);
    }
  });
  const seeds=[
    ['cancelled',s=>s.replace("if(entry.status!=='Pending')return entry.status;","if(entry.status==='Consumed')return entry.status;"),s=>s.length===3&&s[0].action==='toggle'&&s[1].action==='toggle'&&s[2].action==='reply'&&s[2].ticket===1&&s[2].outcome===0],
    ['duplicate',s=>s.replace("if(entry.status!=='Pending')return entry.status;","if(entry.status==='Cancelled')return entry.status;"),s=>s.length===2&&s.every(e=>e.action==='reply'&&e.ticket===0&&e.outcome===0)],
    ['superseded',s=>s.replace("if(entry.status!=='Pending')return entry.status;","if(entry.status!=='Pending'&&!(entry.status==='Cancelled'&&!reply.kind))return entry.status;"),s=>s.length===3&&s[0].action==='refresh'&&s[1].action==='reply'&&s[1].ticket===1&&s[1].outcome===0&&s[2].action==='reply'&&s[2].ticket===0&&s[2].outcome===0],
    ['no-abort',s=>s.replace('entry.controller.abort();','void entry.controller;'),s=>s.length===1&&s[0].action==='refresh'],
    ['failure-kind',s=>s.replace("Network:'offline',Timeout:'timeout'","Network:'offline',Timeout:'offline'"),s=>s.length===1&&s[0].action==='reply'&&s[0].outcome===4],
    ['keyed-row',s=>s.replace('let node=old.get(row.key);','let node=old.get(row.key);if(node){node.remove();node=null;}'),s=>s.length===3&&s[0].action==='reply'&&s[0].ticket===0&&s[0].outcome===0&&s[1].action==='refresh'&&s[2].action==='reply'&&s[2].ticket===1&&s[2].outcome===0],
    ['gate-failure',s=>s.replaceAll('resource.failure=null;resource.failed=false;','void resource.failure;void resource.failed;'),s=>s.length===3&&s[0].action==='toggle'&&s[1].action==='reply'&&s[1].ticket===1&&s[1].outcome===4&&s[2].action==='toggle'],
  ];
  test('feed seeded mutations fail the same generated comparison',async()=>{
    const schedules=await generated(3);
    const failures=[];
    for(const [name,mutate,select] of seeds) {
      const schedule=schedules.find(select);expect(schedule,name).toBeDefined();
      try{await compare(schedule);}catch(error){failures.push({name,control:String(error)});}
      mutate.seed=name;
      await expect(compare(schedule,mutate),name).rejects.toThrow();
      expect(mutate.applied,name+' mutates the emitted artifact').toBe(true);
      console.info(`feed seed refused: ${name} ${JSON.stringify(schedule)}`);
    }
    expect(failures).toEqual([]);
  },60000);
  test.skipIf(!process.env.EXACT_WEB_FEED_HOURLY)('feed hourly seeded schedules through four events',async()=>{
    const before={...timing};const all=await generated(4),schedules=sample(all,512),start=performance.now(),failures=[];console.info(`feed schedule sample seed=${sampleSeed}: ${schedules.length}/${all.length}`);
    for(const [index,schedule] of schedules.entries()) {
      try{await compare(schedule);}catch(error){failures.push({schedule,error:String(error)});}
      if((index+1)%1000===0)console.info(`feed hourly progress: ${index+1}/${schedules.length}; ${failures.length} failures; ${(performance.now()-start)/1000} s`);
    }
    if(failures.length){await mkdir('target',{recursive:true});await Bun.write('target/webrt-schedule-failures.json',JSON.stringify(failures));}
    console.info(`schedule failures: ${failures.length}; details: target/webrt-schedule-failures.json`);
    console.info(`feed hourly: ${schedules.length} schedules, ${schedules.reduce((n,s)=>n+s.length+1,0)} steps, ${performance.now()-start} ms`);
    console.info(`feed timing ms: ${JSON.stringify(phase(before))}`);
    expect(failures.length).toBe(0);
  },3600000);
  compare.timing=timing;
  return compare;
}
