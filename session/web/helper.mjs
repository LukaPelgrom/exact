import {Cdp,chromium,quitBrowser} from '../../tools/browser/launch.mjs';
import {spawn} from 'node:child_process';
import {createServer} from 'node:http';
import {existsSync,readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createInterface} from 'node:readline';
import {randomBytes} from 'node:crypto';

const [dir,holder,initialRevision,initialSite="publication",mode]=process.argv.slice(2);
const authored=mode==='test';
const profile='profile-'+process.pid;
let browser,cdp,exited,server,context,page,documentId,closing=false,booted=false,replacement;
let at={applied:0,presented:0},generation=1;
let awaitingEdit,selectedFrame,launchRevision=initialRevision;
let parkedDecisions=new Map(),restoring=Promise.resolve(),recoveryDocument;
const session=randomBytes(6).readUIntBE(0,6),emit=value=>process.stdout.write(JSON.stringify(value)+'\n');
const call=(method,params={})=>cdp.send(method,params,page);
async function evaluate(expression,contextId){
  const result=await call('Runtime.evaluate',{expression,contextId,awaitPromise:true,returnByValue:true});
  if(result.exceptionDetails)throw Error(result.exceptionDetails.text+': '+JSON.stringify(result.exceptionDetails.exception));
  return result.result.value;
}
const surface='document.body.sessionHost';
async function settle(){
  await evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
  return evaluate(surface+'.frame()');
}
async function fresh(){
  if(context)await cdp.send('Target.disposeBrowserContext',{browserContextId:context});
  ({browserContextId:context}=await cdp.send('Target.createBrowserContext'));
  const {targetId}=await cdp.send('Target.createTarget',{url:'about:blank',browserContextId:context});
  ({sessionId:page}=await cdp.send('Target.attachToTarget',{targetId,flatten:true}));
  await call('Page.enable');
  await call('Runtime.enable');
  await call('Runtime.addBinding',{name:'exactSessionRestore'});
  await call('Page.addScriptToEvaluateOnNewDocument',{source:(process.env.EXACT_SESSION_HOLD_PRESENTATION?'self.exactSessionHeld=true;':'')+"self.exactSessionDocument=crypto.randomUUID();self.exactSessionCold=true;self.fetch=(url,options)=>new Promise((resolve,reject)=>{options.signal.addEventListener('abort',()=>reject(new DOMException('Cancelled','AbortError')));});"});
  booted=false;documentId=undefined;at={applied:0,presented:0};
  awaitingEdit=undefined;selectedFrame=undefined;parkedDecisions=new Map();recoveryDocument=undefined;
}
async function stop(){
  if(closing)return;
  try{
    if(browser)await quitBrowser(browser,cdp,exited,{kill:()=>browser.kill('SIGKILL')});
  }finally{
    try{
      await stopServing(server);
    }finally{
      if(replacement)await stopServing(replacement.server);
    }
  }
  closing=true;
}
class InputRefusal extends Error {
  constructor(verb,id,reason,missing){
    super(verb+' `'+id+'`: '+reason);
    this.missing=missing;
  }
}
function browserInput(host,verb,id,motion,testing){
  const node=host.node(id);
  if(!node)return {missing:true,reason:'use a mounted test id'};
  const style=getComputedStyle(node);
  const scrolls=value=>/^(auto|scroll)$/.test(value);
  const horizontal=!scrolls(style.overflowY)&&scrolls(style.overflowX);
  const actionable=n=>n.matches('button,input,select,textarea,a[href],summary,[role="button"]')||
    n.onclick||Object.keys(n._events||{}).some(key=>key.startsWith('click:'));
  const eligible=verb==='scroll'?scrolls(horizontal?style.overflowX:style.overflowY):
    verb==='type'?node.matches('input:read-write,textarea:read-write')||node.isContentEditable:
    verb==='enter'?node.matches('input:read-write[data-submit]')&&node.form:
    actionable(node)||node._eventRun;
  if(node.closest('[inert]'))return {reason:'the control is inert'};
  if(node.matches(':disabled')||node.closest('[aria-disabled="true"]'))return {reason:'the control is disabled'};
  if(!eligible)return {reason:'use a control that accepts this input'};
  if(!node.checkVisibility({checkOpacity:true,checkVisibilityCSS:true}))return {reason:'enable and reveal the control'};
  if(verb==='scroll'){
    const maximum=Math.max(0,horizontal?node.scrollWidth-node.clientWidth:node.scrollHeight-node.clientHeight);
    const old=horizontal?node.scrollLeft:node.scrollTop;
    const offset=Math.max(0,Math.min(maximum,motion==='Start'?0:motion==='End'?maximum:motion.By!==undefined?old+motion.By:motion.Offset));
    if(!Number.isFinite(offset))return {reason:'use a finite scroll offset'};
    node.scrollTo({left:horizontal?offset:node.scrollLeft,top:horizontal?node.scrollTop:offset,behavior:'instant'});
    return {offset:horizontal?node.scrollLeft:node.scrollTop,maximum};
  }
  if(!testing)node.scrollIntoView({block:'center'});
  const box=node.getBoundingClientRect();
  const x=box.x+box.width/2,y=box.y+box.height/2;
  if(testing){
    const hit=document.elementFromPoint(x,y);
    if(!hit||!box.width||!box.height)return {reason:'the control center is outside the viewport'};
    function obstruction(target){
      if(!node.contains(target))return 'another element covered the control center';
      for(let n=target;n!==node;n=n.parentElement){
        if(actionable(n))return 'the press would activate nested control '+(n.dataset.testid||n.localName);
      }
    }
    const reason=obstruction(hit);
    if(reason)return {reason};
    // Keep the actual element. A render can reuse a test ID before mouseup.
    const receipt=host.delivery={node,id,secure:node.type==='password'};
    const events=new AbortController();
    receipt.finish=()=>{
      events.abort();
      delete host.delivery;
    };
    // Capture sees clicks even when a descendant stops propagation below the control.
    node.addEventListener('click',event=>{
      if(event.isTrusted)receipt.click=true;
    },{signal:events.signal});
    if(verb==='enter'){
      node.addEventListener('keydown',event=>{
        if(event.isTrusted&&event.key==='Enter')receipt.enter=true;
      },{capture:true,signal:events.signal});
      node.form.addEventListener('submit',event=>{
        if(event.isTrusted&&receipt.enter)receipt.submitted=true;
      },{capture:true,signal:events.signal});
    }
    for(const kind of ['pointerdown','mousedown','pointerup','mouseup','click','beforeinput','input']){
      addEventListener(kind,event=>{
        if(!event.isTrusted)return;
        const blocked=obstruction(event.target);
        if(blocked){
          event.preventDefault();
          event.stopImmediatePropagation();
          receipt.missed=blocked;
          return;
        }
        if(kind==='click')receipt.origin=event.target.dataset.testid;
        else receipt[kind]=true;
        if(kind==='input'){
          receipt.secure||=node.type==='password';
          receipt.delivered=node.value;
        }
      },{capture:true,signal:events.signal});
    }
  }
  return {x,y};
}
async function input(verb,id,motion){
  const result=await evaluate(`(${browserInput})(${surface},${JSON.stringify(verb)},${JSON.stringify(id)},${JSON.stringify(motion)},${authored})`);
  if(result.reason)throw new InputRefusal(verb,id,result.reason,Boolean(result.missing));
  return result;
}
async function inputBox(verb,id){
  const box=await input(verb,id);
  for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{type,...box,button:'left',clickCount:1});
}
async function requireFocus(verb,id){
  if(authored&&!await evaluate(`(()=>{const d=${surface}.delivery;
    if(d?.click&&!d.missed&&d.node===document.activeElement&&d.node===${surface}.node(d.id))return true;
    d?.finish();
    return false;
  })()`))throw new InputRefusal(verb,id,'the target did not receive focus');
}

// DevTools searches open and closed shadow roots. It can also return text matches.
async function checkPasswords(clip){
  function overlaps({x,y,width,height}){
    if(!(this instanceof HTMLInputElement)||this.type.toLowerCase()!=='password')return false;
    if(!this.checkVisibility({checkOpacity:true,checkVisibilityCSS:true}))return false;
    const r=this.getBoundingClientRect();
    return x<scrollX+r.right&&y<scrollY+r.bottom&&x+width>scrollX+r.left&&y+height>scrollY+r.top;
  }
  await call('DOM.enable');
  try{
    await call('DOM.getDocument',{depth:0});
    const {searchId,resultCount}=await call('DOM.performSearch',{query:'input'});
    try{
      if(!resultCount)return;
      const {nodeIds}=await call('DOM.getSearchResults',{searchId,fromIndex:0,toIndex:resultCount});
      for(const nodeId of nodeIds){
        const {object}=await call('DOM.resolveNode',{nodeId,objectGroup:searchId});
        const {result}=await call('Runtime.callFunctionOn',{objectId:object.objectId,
          functionDeclaration:overlaps.toString(),arguments:[{value:clip}],returnByValue:true});
        if(result.value!==false)throw Error('Keep password fields outside the screenshot region');
      }
    }finally{
      await Promise.all([
        call('DOM.discardSearchResults',{searchId}),
        call('Runtime.releaseObjectGroup',{objectGroup:searchId}),
      ]);
    }
  }finally{
    await call('DOM.disable');
  }
}

// Take the reading synchronously with the revision that qualifies it. Wait
// for presentation, never for a particular assertion value.
async function presented(documentId,op,value){
  const host=document.body.sessionHost;
  // Even a synchronous export needs its module graph on first use.
  if(host.waitForAppModule)await host.waitForAppModule();
  for(let attempt=0;attempt<8;attempt++){
    const before=host.frame().at.applied;
    await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
    if(self.exactSessionDocument!==documentId||document.body.sessionHost!==host)
      throw Error('The browser changed documents during '+op);
    const {at,url}=host.frame();
    if(!at.presented||before!==at.presented||at.applied!==at.presented)continue;
    if(op==='open'||op==='back'){
      if(url!==value||location.pathname+location.search+location.hash!==value)
        throw Error('Expected '+op+' to present '+value+', got '+url+' at '+location.href);
    }
    if(op==='has')return {at,has:!!host.node(value)};
    if(op==='screenshot'){
      const node=host.node(value.test_id);
      if(!node)return {at,missing:true};
      const [left,top,width,height]=value.rect;
      const {boundingClientRect:box,intersectionRect:visible}=await new Promise(resolve=>{
        const observer=new IntersectionObserver(([entry])=>{observer.disconnect();resolve(entry)});
        observer.observe(node);
      });
      if(host.frame().at.applied!==at.presented||host.node(value.test_id)!==node)continue;
      const x=box.left+left,y=box.top+top;
      const clip={x:Math.round(x+scrollX),y:Math.round(y+scrollY),width,height,scale:1};
      const fits=(x,y)=>x>=visible.left&&y>=visible.top&&x+width<=visible.right&&y+height<=visible.bottom;
      if(!node.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})||
         !fits(x,y)||!fits(clip.x-scrollX,clip.y-scrollY))
        return {at,reason:'keep the whole screenshot region inside the visible target'};
      return {at,clip};
    }
    if(op==='texts'){
      const node=value&&host.node(value);
      if(!node)return {at,missing:true};
      if(node.type==='password')return {at,secure:node.value?'value present':'empty'};
      if(node.matches('input,textarea'))return {at,texts:[node.value]};
      const mounted=node.querySelector('input,textarea,select,[contenteditable]:not([contenteditable="false"]),[data-exact-editor]');
      const field=mounted?(mounted.dataset.testid||mounted.id||mounted.localName):host.declaredFieldUnder(value);
      if(field)return {at,field};
      return {at,texts:host.texts(value)};
    }
    if(op==='press'||op==='type'||op==='enter'){
      const d=host.delivery,id=op==='type'?value.test_id:value;
      d?.finish();
      if(!d?.pointerdown||!d.click||d.missed||d.id!==id){
        const cause=d?.missed||(!d?.click&&d?.origin&&'click from '+d.origin+' did not reach the control');
        return {at,reason:'the target did not receive the trusted press'+(cause?': '+cause:'')};
      }
      if(op==='enter'&&!d.submitted)return {at,reason:'Enter did not submit the field'};
      if(op==='type'){
        const field=host.node(id);
        if(!field||field!==d.node)return {at,reason:'the edit target changed'};
        const actual=d.input&&d.delivered!==value.text?d.delivered:field.value;
        if(!d.input||actual!==value.text){
          const detail=d.secure||field.type==='password'?'secure value withheld':
            'expected '+JSON.stringify(value.text)+', got '+JSON.stringify(actual);
          return {at,reason:(d.input?'incomplete replacement: ':'no trusted edit: ')+detail};
        }
      }
    }
    return {at};
  }
  throw Error('The browser did not present a stable revision for '+op);
}
async function observe(op,value){
  const found=await evaluate(`(${presented})(${JSON.stringify(documentId)},${JSON.stringify(op)},${JSON.stringify(value)})`);
  at=found.at;
  if(found.clip)await checkPasswords(found.clip);
  if(found.secure)throw Error('Cannot compare secure text for '+value+' ('+found.secure+')');
  if(found.field)throw Error('Cannot compare text for `'+value+'` because it contains field `'+found.field+'`. Assert on the field or on the text node directly.');
  if(found.missing)throw new InputRefusal(op==='texts'?'expect text':op,value.test_id??value,'missing mounted target',true);
  if(found.reason)throw new InputRefusal(op,value.test_id??value,found.reason);
  return found;
}
async function typeText(text){
  const capture=await call('Runtime.evaluate',{expression:`(()=>{
    let secure;
    const cleanup=()=>{
      document.removeEventListener('beforeinput',capture,true);
      document.removeEventListener('input',capture,true);
    };
    const capture=event=>{
      if(!event.isTrusted)return;
      cleanup();
      const node=event.target;
      secure=node instanceof HTMLInputElement&&node.type==='password';
    };
    document.addEventListener('beforeinput',capture,true);
    document.addEventListener('input',capture,true);
    return ()=>{
      cleanup();
      return secure;
    };
  })()`});
  const objectId=capture.result?.objectId;
  if(!objectId)throw Error('Could not observe the browser input target');
  let secure;
  try{
    if(text)await call('Input.insertText',{text});
    else for(const type of ['rawKeyDown','keyUp'])await call('Input.dispatchKeyEvent',{type,key:'Backspace',code:'Backspace',windowsVirtualKeyCode:8});
  }finally{
    try{
      const read=await call('Runtime.callFunctionOn',{objectId,functionDeclaration:'function(){return this()}',returnByValue:true});
      secure=read.result?.value;
    }finally{
      await call('Runtime.releaseObject',{objectId});
    }
  }
  return secure;
}
async function beginReplacement(name,edit,revision){
  if(replacement||awaitingEdit)throw Error('Settle the previous offer before reopening');
  if(name!=='reopen-a'&&name!=='reopen-b')throw Error('The replacement publication has no slot');
  const next=await serve(join(dir,name));
  replacement={server,context,page,documentId,booted,at,generation,launchRevision,parkedDecisions,recoveryDocument,edit};
  server=next;context=undefined;generation++;launchRevision=revision;
  try{await fresh();}
  catch(error){await decideReplacement(false);throw error;}
}
async function reopenEdit(name,revision,id){
  const url=await evaluate(surface+'.frame().url');
  await beginReplacement(name,true,revision);
  try{
    const opened=await act({open:url});
    if(opened.opened.Err)throw Error('Open the edited publication: '+JSON.stringify(opened.opened.Err));
    awaitingEdit={id,document:documentId};
    return {token_set:'reopen'};
  }catch(error){await decideReplacement(false);throw error;}
}
async function decideReplacement(accept){
  const before=replacement;
  if(accept){
    try{
      resources();
      await cdp.send('Target.disposeBrowserContext',{browserContextId:before.context});
    }catch(error){
      try{await decideReplacement(false);}
      catch(dispose){throw Error(error.message+'; '+dispose.message);}
      finally{resources();}
      throw error;
    }
    replacement=undefined;
    await stopServing(before.server);
  }else{
    const rejected={context,server};
    ({server,context,page,documentId,booted,at,generation,launchRevision,parkedDecisions,recoveryDocument}=before);
    replacement=undefined;
    awaitingEdit=undefined;
    selectedFrame=undefined;
    try{
      if(rejected.context)await cdp.send('Target.disposeBrowserContext',{browserContextId:rejected.context});
    }catch(error){
      throw Error('Dispose candidate context '+rejected.context+': '+error.message);
    }finally{
      await stopServing(rejected.server);
    }
  }
}
async function keepEdit(op,value){
  const {styles,sites,edit_css:css,dial_sites:dialSites}=value.publication;
  if(awaitingEdit)throw Error('Settle the current edit before making an offer');
  const selection=value.held_selection?selectedFrame:null;
  selectedFrame=undefined;
  awaitingEdit={id:value.offer,document:documentId};
  const applied=await evaluate(`(()=>{const host=document.body?.sessionHost;
    if(self.exactSessionDocument!==${JSON.stringify(documentId)}||!host)return false;
    const entry=navigation.currentEntry?.id;
    if(${!!value.held_selection}){
      const selected=${JSON.stringify(selection??null)},at=host.selectionRevision();
      if(!selected||selected.document!==self.exactSessionDocument||selected.entry!==entry
        ||selected.at.applied!==at.applied||selected.at.presented!==at.presented)return false;
    }
    host.setTokens(${JSON.stringify(styles)},${JSON.stringify(sites)},${awaitingEdit.id},${JSON.stringify(css)},${JSON.stringify(dialSites)});
    return {entry};})()`);
  if(!applied){
    awaitingEdit=undefined;
    if(value.held_selection){
      const error=Error('The selected presentation changed');
      error.staleSelection=true;
      throw error;
    }
    throw new InputRefusal(op.replace('_','-'),value.name??value.test_id,
      'The document changed before the edit; reopen the page before editing',false);
  }
  awaitingEdit.entry=applied.entry;
  if(op==='set_token'){return {token_set:'kept'};}
  return {style_set:'kept'};
}
function position(frame){
  const work=frame.requests.map(w=>({capability:{session,generation,owner:0,ticket:w.ticket,kind:'OneShot'},target:w.target,method:w.method,url:w.url,body:[...Buffer.from(w.body)],headers:w.headers,forced:w.forced}));
  return {at:frame.at,url:frame.url,work};
}
async function readPosition(selection){
  if(!booted)return {at,url:'/',work:[]};
  const expected=selection?selectedFrame:awaitingEdit;
  selectedFrame=undefined;
  const frame=await evaluate(`(()=>{
    const host=document.body?.sessionHost, expected=${JSON.stringify(expected??{document:documentId})};
    if(!host||self.exactSessionDocument!==expected.document)return null;
    const frame=host.frame();
    if(expected.entry!==undefined&&navigation.currentEntry?.id!==expected.entry)return null;
    if(expected.at&&(frame.at.applied!==expected.at.applied||frame.at.presented!==expected.at.presented))return null;
    return frame;})()`).catch(error=>{
      if(!documentMoved(error))throw error;
    });
  if(!frame)throw Error(selection?'The selected presentation changed; wait for it to present and try select again':
    'The document changed; reopen it before editing or selecting');
  return position(frame);
}
const documentMoved=error=>/Execution context was destroyed|Cannot find context|Inspected target navigated/.test(error.message);
async function editFrame(record){
  try{
    const frame=await evaluate(`(async()=>{const host=document.body?.sessionHost;
      if(self.exactSessionDocument!==${JSON.stringify(documentId)}||!host)return null;
      const revision=()=>host.selectionRevision?.()??host.frame().at;
      let at=revision();
      if(at.applied!==at.presented){
        await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
        at=revision();
      }
      return {at,url:location.pathname+location.search+location.hash,entry:navigation.currentEntry?.id};})()`);
    if(frame){
      awaitingEdit.entry??=frame.entry;
      awaitingEdit.at=frame.at;
      return frame;
    }
  }catch(error){
    if(!documentMoved(error))throw error;
  }
  const [op,value]=Object.entries(record)[0];
  throw new InputRefusal(op.replace('_','-'),value.name??value.test_id,
    'The document changed after the edit; reopen the session at its last checkpoint',false);
}
function matchesOffer(offer,checkEntry){
  const document=`self.exactSessionDocument===${JSON.stringify(offer.document)}`;
  return checkEntry?`${document}&&navigation.currentEntry?.id===${JSON.stringify(offer.entry)}`:document;
}
async function finishEdit(offer,accepted,contextId){
  try{
    return await evaluate(`${matchesOffer(offer,accepted)}
      ? document.body?.sessionHost?.finishEdit(${offer.id},${accepted}) : null`,contextId);
  }catch(error){if(!documentMoved(error))throw error;}
}
async function finishParked(id,parked,contextId){
  try{
    const result=await finishEdit(parked.offer,parked.accepted,contextId);
    if(result)parkedDecisions.delete(id);
    if(result==='reload')recoveryDocument=parked.offer.document;
  }catch{
    parkedDecisions.delete(id);
    recoveryDocument=parked.offer.document;
  }
}
function restoreEdit(message){
  if(message.sessionId!==page||message.method!=='Runtime.bindingCalled'||message.params.name!=='exactSessionRestore')return;
  const id=Number(message.params.payload),parked=parkedDecisions.get(id);
  if(parked)restoring=restoring.then(()=>finishParked(id,parked,message.params.executionContextId));
}
async function decideEdit(id,accepted){
  const offer=awaitingEdit;
  if(!offer)return accepted?{}:{editAbsent:true};
  if(offer.id!==id)throw Error('The decision does not name the current edit offer');
  awaitingEdit=undefined;
  if(replacement?.edit){
    if(accepted&&!await evaluate(matchesOffer(offer,true)))
      throw Error('The edited publication departed before acceptance');
    await decideReplacement(accepted);
    return accepted?{editAcknowledged:true}:{editAbsent:true};
  }
  parkedDecisions.set(id,{offer,accepted});
  const settled=await finishEdit(offer,accepted).catch(error=>{
    parkedDecisions.delete(id);
    throw error;
  });
  if(settled)parkedDecisions.delete(id);
  if(settled==='settled')return {editAcknowledged:true};
  if(!settled&&!accepted)return {editDeferred:true};
  if(settled==='reload')throw Error('The document could not restore the offered edit');
  throw Error('The document did not apply the edit decision');
}
async function settleTraversal(destination){
  for(let n=0;n<500;n++){
    try{
      if(await evaluate(`location.href===${JSON.stringify(destination)}&&!!document.body?.sessionHost`)){
        await restoring;
        const found=await evaluate('self.exactSessionDocument');
        for(const [id,{offer,accepted}] of parkedDecisions){
          if(offer.document===found)await finishParked(id,{offer,accepted});
        }
        return found;
      }
    }catch(error){if(!documentMoved(error))throw error;}
    await new Promise(resolve=>setTimeout(resolve,10));
  }
  throw Error('The destination has no development session surface; reopen the page');
}
async function selectNode(candidate){
  if(!booted)return {at,result:{Ok:{selection_read:{Err:'not_mounted'}}}};
  selectedFrame=undefined;
  const picked=await evaluate(`(async()=>{
    const host=document.body?.sessionHost;
    if(!host)return null;
    const before=host.selectionRevision();
    if(before.applied!==before.presented)
      await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
    if(document.body?.sessionHost!==host)return null;
    const at=host.selectionRevision();
    if(at.applied!==at.presented)return null;
    const candidate=${JSON.stringify(candidate)};
    const live=self.exactSessionDocument===${JSON.stringify(documentId)};
    const located=live?candidate.site?.here:candidate.site?.launched;
    if(located?.Err)return {at,result:{Ok:{selection_stale:located.Err}}};
    const site=located&&{...located.Ok,keys:candidate.site.keys};
    const reading=host.selectionNode({target:candidate.target,site});
    if(reading.Ok)reading.Ok.source_revision=live?candidate.source_revision:${JSON.stringify(launchRevision)};
    const frame={document:self.exactSessionDocument,entry:navigation.currentEntry?.id,at};
    return {at,frame,result:{Ok:{selection_read:reading}}};
  })()`);
  if(!picked)throw Error('The selected presentation changed; wait for it to present and try select again');
  selectedFrame=picked.frame;
  return picked;
}
function readSelected(host,{expected,property},revision){
  const at=host.selectionRevision();
  if(at.applied!==expected.presented||at.presented!==expected.presented||revision!==expected.source_revision)
    throw Error('The presentation changed while reading the selection; read it again');
  return host.readSelected(expected,property);
}
// Runs in the page in one task. Range rectangles follow the browser's breaks,
// alignment, bidi runs and scrolling. An empty string measures the font ascent
// and descent without shaping the page's text a second time.
function textGeometry(root,nodes,at){
  const {owns}=document.body.sessionHost;
  if(!owns?.(root))throw Error('Inspect a node mounted by this web session');
  const pending={status:'pending',reason:'Wait for presentation and font loading, then inspect again.'};
  if(at.applied!==at.presented||document.fonts.status==='loading')return pending;
  const range=document.createRange(),fonts=new Map(),rows=[],checked=new Set();
  let context;
  const unsupported=reason=>({kind:'unsupported',reason});
  function readText(element,style){
    const runs=Array.from(element.childNodes).filter(child=>child.nodeType===Node.TEXT_NODE);
    if(!runs.length)return;
    if(element.childElementCount)return unsupported('Mixed inline content');
    if(style.writingMode!=='horizontal-tb'||!style.font)return unsupported('Writing mode or font');
    // Ellipsis affects the inline content of the line's own block.
    let block=style;
    for(let n=element.parentElement;n&&(block.display==='inline'||block.display==='contents');n=n.parentElement)
      block=getComputedStyle(n);
    if(block.textOverflow!=='clip')return unsupported('Ellipsis');
    for(let n=element;n&&!checked.has(n);n=n.parentElement){
      const s=n===element?style:getComputedStyle(n);
      if(s.webkitLineClamp!=='none')return unsupported('Line clamping');
      if(s.transform!=='none'||s.translate!=='none'||s.rotate!=='none'||s.scale!=='none'||s.zoom!=='1')
        return unsupported('Transformed text');
    }
    for(let n=element;n&&!checked.has(n);n=n.parentElement)checked.add(n);
    if(!fonts.has(style.font)){
      context??=document.createElement('canvas').getContext('2d');
      if(!context)return unsupported('Font metrics unavailable');
      context.font=style.font;
      fonts.set(style.font,context.measureText(''));
    }
    const {fontBoundingBoxAscent:ascent,fontBoundingBoxDescent:descent}=fonts.get(style.font);
    const lines=new Map();
    for(const run of runs){
      range.selectNodeContents(run);
      for(const rect of range.getClientRects()){
        if(rect.height!==ascent+descent)return unsupported('Font metrics differ from the laid-out range');
        const line=lines.get(rect.top);
        if(!line)lines.set(rect.top,{left:rect.left,right:rect.right,baseline:rect.top+ascent,ascent,descent});
        else{
          line.left=Math.min(line.left,rect.left);
          line.right=Math.max(line.right,rect.right);
        }
      }
    }
    return {kind:'advance',lines:[...lines.values()]};
  }
  nodes.forEach((element,node)=>{
    if(!root.contains(element)||!owns(element))return;
    const style=getComputedStyle(element);
    if(style.visibility!=='visible'||!element.getClientRects().length)return;
    const row={node,test_id:element.dataset.testid??null};
    if(element.closest('input,textarea,select,[contenteditable]:not([contenteditable="false"]),[data-exact-editor]')||style.webkitTextSecurity!=='none'){
      rows.push({...row,text:{kind:'protected'}});
      return;
    }
    const {left,top,right,bottom}=element.getBoundingClientRect();
    rows.push({...row,box:{left,top,right,bottom},text:readText(element,style)});
  });
  return document.fonts.status==='loading'?pending:{status:'ready',presented:at.presented,nodes:rows};
}

async function inspectLines(query){
  return evaluate(`(()=>{
    const host=${surface},query=${JSON.stringify(query)};
    const revision=self.exactSessionDocument===${JSON.stringify(documentId)}?
      query.source_revision:${JSON.stringify(launchRevision)};
    const nodes=document.body.querySelectorAll('[data-site]');
    const site=query.expected?
      (${readSelected})(host,{expected:query.expected,property:null},revision).inspected:
      host.inspect(query.id);
    const root=query.expected?nodes[query.expected.node]:host.node(query.id);
    const at=host.selectionRevision?.()??host.frame().at;
    const geometry=(${textGeometry})(root,nodes,at);
    return {at,result:{Ok:{published_site:{...site,source_revision:revision,geometry}}}};
  })()`);
}

async function act(record,receipt){
  const [op,value]=typeof record==='string'?[record,undefined]:Object.entries(record)[0];
  if(op==='close'){await stop();return 'closed';}
  if(op==='relaunch'){generation++;server.resetPublication();await fresh();return 'relaunched';}
  if(op==='open'){
    if(!booted){
      const destination=`http://127.0.0.1:${server.address().port}/`;
      await call('Page.navigate',{url:destination});
      documentId=await settleTraversal(destination);
      booted=true;
    }
    const opened=await evaluate(`${surface}.open(${JSON.stringify(value)})`);
    if(authored&&opened.Ok!==undefined)await observe(op,opened.Ok);
    return {opened};
  }
  if(!booted){
    if(op==='url')return {url:'/'};
    if(op==='texts')return {texts:[]};
    if(op==='style')return {style:null};
    if(op==='requests')return {requests:[]};
    if(op==='cancelled')return {cancelled:[]};
    if(op==='revisions')return 'revisions';
    throw Error('Open a URL before sending input or a completion');
  }
  if((op==='set_token'||op==='set_style')&&!(Number.isSafeInteger(value.offer)&&value.offer>0))
    throw Error('The session must name the edit offer');
  if(op==='set_token'&&value.publication.reopen)return reopenEdit(value.publication.reopen,value.publication.revision,value.offer);
  if(op==='set_token'||op==='set_style')return keepEdit(op,value);
  if(authored&&op==='texts')return {texts:(await observe(op,value)).texts};
  if(authored&&op==='has')return {has:(await observe(op,value)).has};
  if(authored&&op==='screenshot'){
    const before=await observe(op,value);
    const {data}=await call('Page.captureScreenshot',{clip:before.clip,captureBeyondViewport:false});
    const after=await observe(op,value);
    if(before.at.presented!==after.at.presented||JSON.stringify(before.clip)!==JSON.stringify(after.clip))
      throw Error('The screenshot region changed during capture. Wait for a stable frame.');
    return {screenshot:data};
  }
  if(authored&&op==='enter'){
    await inputBox(op,value);
    await requireFocus(op,value);
    const key={key:'Enter',code:'Enter',windowsVirtualKeyCode:13};
    await call('Input.dispatchKeyEvent',{type:'keyDown',...key,text:'\r'});
    await call('Input.dispatchKeyEvent',{type:'keyUp',...key});
    await observe(op,value);
    const {verdict}=await evaluate(surface+'.frame()');
    return {input:{verdict,through:'platform'}};
  }
  const kind=op==='type'?'input':'click',before=(await evaluate(surface+'.frame()')).input?.[kind]?.serial||0;
  let secureType;
  switch(op){
    case 'scroll': {
      const position=await input('scroll',value.test_id,value.motion);
      await settle();
      return {scrolled:{position,through:'platform'}};
    }
    case 'style_trace': return {style_trace:await evaluate(`${surface}.styleTrace(${JSON.stringify(value.test_id)},${JSON.stringify(value.property)})`)};
    case 'style': return {style:await evaluate(`${surface}.style(${JSON.stringify(value.test_id)},${JSON.stringify(value.property)})`)};
    case 'press': await inputBox('press',value);break;
    case 'type': {
      await inputBox('type',value.test_id);
      await requireFocus(op,value.test_id);
      await call('Input.dispatchKeyEvent',{type:'rawKeyDown',key:'a',code:'KeyA',windowsVirtualKeyCode:65,modifiers:process.platform==='darwin'?4:2,commands:['selectAll']});
      await call('Input.dispatchKeyEvent',{type:'keyUp',key:'a',code:'KeyA',windowsVirtualKeyCode:65});
      await requireFocus(op,value.test_id);
      secureType=await typeText(value.text);
      break;
    }
    case 'back': {
      const history=await call('Page.getNavigationHistory');
      const previous=history.entries[history.currentIndex-1];
      if(!previous?.url.startsWith(`http://127.0.0.1:${server.address().port}/`))return {input:{verdict:'Accepted',through:{engine:'No previous app entry exists in browser history; no input was dispatched'}}};
      await call('Page.navigateToHistoryEntry',{entryId:previous.id});
      const arrived=await settleTraversal(previous.url);
      if(authored){
        documentId=arrived;
        const url=new URL(previous.url);
        const now=await call('Page.getNavigationHistory');
        if(now.entries[now.currentIndex]?.id!==previous.id)
          throw Error('Back did not reach the previous browser history entry');
        await observe(op,url.pathname+url.search+url.hash);
      }
      break;
    }
    case 'selected': return evaluate(`(${readSelected})(${surface},${JSON.stringify(value)},
      self.exactSessionDocument===${JSON.stringify(documentId)}?
        ${JSON.stringify(value.source_revision)}:${JSON.stringify(launchRevision)})`);
    case 'inspect': return {inspected:await evaluate(`${surface}.inspect(${JSON.stringify(value)})`)};
    case 'published_site': return evaluate(`({
      published_site:{...${surface}.inspect(${JSON.stringify(value.id)}),
        source_revision:self.exactSessionDocument===${JSON.stringify(documentId)}?
          ${JSON.stringify(value.source_revision)}:${JSON.stringify(launchRevision)}}
    })`);
    case 'state': return {state:await evaluate(`${surface}.state(${JSON.stringify(value)})`)};
    case 'mounted_at': return evaluate(`(()=>{
      const {sites,source_revision,live_revision}=${JSON.stringify(value)};
      const revision=self.exactSessionDocument===${JSON.stringify(documentId)}?
        live_revision:${JSON.stringify(launchRevision)};
      if(revision!==source_revision)throw Error('The publication source changed; reopen the page before lookup');
      return {mounted:${surface}.mounted(sites)};
    })()`);
    case 'mounted': return {mounted:await evaluate(`${surface}.mounted(${JSON.stringify(value)})`)};
    case 'texts': return {texts:await evaluate(value?`${surface}.texts(${JSON.stringify(value)})`:`(()=>{const out=[];function walk(n){if(n.nodeType===Node.TEXT_NODE){if(n.textContent.trim())out.push(n.textContent);}else if(n.nodeType===Node.ELEMENT_NODE&&!['SCRIPT','STYLE','TEMPLATE'].includes(n.tagName)){if(n.inert||n.hidden||getComputedStyle(n).display==='none')return;if('value' in n)out.push(String(n.value));for(const child of n.childNodes)walk(child);}}walk(document.body);return out;})()`)};
    case 'url': return {url:(await evaluate(surface+'.frame()')).url};
    case 'requests': return {requests:position(await evaluate(surface+'.frame()')).work};
    case 'cancelled': return {cancelled:await evaluate(`${surface}.cancelled()`)};
    case 'reply': {
      const c=value.capability,frame=await settle();
      let verdict=c.session!==session?'WrongSession':c.generation!==generation?'StaleGeneration':undefined;
      if(c.owner!==0||c.kind!=='OneShot'||!frame.capabilities.some(k=>k.ticket===c.ticket&&k.kind==='OneShot'))verdict??='UnknownCapability';
      if(verdict)return {replied:verdict};
      const r=value.reply;
      // The interim data layer's HTTP refusal is checked against this host's settled frame.
      const cause=r.Response||r.Failed?undefined:r.Called
        ?"an app call's answer was delivered to HTTP work"
        :r.Durable?"a durable completion was delivered to HTTP work"
        :"a canvas draw's answer was delivered to HTTP work";
      const reply=r.Response?{status:r.Response.status,body:Buffer.from(r.Response.body).toString()}
        :r.Failed??{kind:'Unsupported',message:cause};
      const answered=await evaluate(`${surface}.reply(${c.ticket},${JSON.stringify(reply)})`);
      if(cause&&(answered==='Accepted'||answered==='CommitRefused'||answered?.reply_commit_refused))
        return {reply_refused:{cause}};
      return typeof answered==='string'?{replied:answered}:answered;
    }
    case 'revisions': return 'revisions';
    default: throw Error(`Unknown host record ${op}; use the host record interface`);
  }
  const frame=await evaluate(surface+'.frame()');
  if(authored&&op!=='back')await observe(op,value);
  if(op!=='back'&&(!frame.input?.[kind]?.trusted||frame.input[kind].serial<=before))throw Error('Input did not take the platform path; dispatch trusted browser input');
  if(op==='type')receipt.typeCapture={secure:secureType,accepted:frame.verdict==='Accepted'};
  return {input:{verdict:frame.verdict,through:'platform'}};
}
async function serve(initial){
  let site,routes;
  function setPublication(next){
    let rows;
    try{rows=JSON.parse(readFileSync(join(next,'routes.json')));}
    catch(error){if(error.code!=='ENOENT')throw error;rows=[{pattern:'/',document:'index.html'}];}
    routes=Array.isArray(rows)?rows:Object.entries(rows).map(([pattern,document])=>({pattern,document}));
    site=next;
  }
  setPublication(initial);
  const server=createServer((req,res)=>{
    try{
      const region=/^\/regions\/[\w-]{43}\.js$/.test(req.url);
      const appModule=/^\/assets\/app\.[a-f0-9]{12}(?:\/m\d+)?\.mjs$/.test(req.url);
      if((region||appModule)&&existsSync(join(site,req.url))){
        return res.setHeader('Content-Type','text/javascript').end(readFileSync(join(site,req.url)));
      }
      const path=req.url.split(/[?#]/)[0].split('/').map(decodeURIComponent);
      const row=routes.find(r=>r.url===req.url)??routes.find(r=>r.head_path&&JSON.stringify(r.url.split('/').map(decodeURIComponent))===JSON.stringify(path))??routes.find(r=>!r.url&&!r.notfound&&r.pattern.split('/').length===path.length&&r.pattern.split('/').every((p,i)=>p.startsWith(':')?!!path[i]:p===path[i]))??routes.find(r=>r.notfound);
      res.setHeader('Content-Type','text/html');res.statusCode=row?.status??(row?200:404);
      if(row?.redirect){res.setHeader('Location',row.redirect);res.end();}
      else res.end(readFileSync(join(site,row?.document??'404.html')));
    }catch(error){res.statusCode=500;res.end(String(error));}
  });
  server.setPublication=setPublication;
  server.resetPublication=()=>setPublication(initial);
  server.keepPublication=()=>{initial=site;};
  await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});
  return server;
}
async function stopServing(served){
  if(!served?.listening)return;
  served.closeAllConnections();
  await new Promise(resolve=>served.close(resolve));
}
function resources(){
  const {port}=server.address();
  writeFileSync(join(dir,'resources.json'),JSON.stringify({holder,port,browser:browser.pid,helper:process.pid,context,profile}));
  return port;
}
async function reloadEdit(name,target,baseline,sourceRevision){
  if(!['accepted-a','accepted-b','reopen-a','reopen-b'].includes(name))throw Error('The accepted publication has no recovery slot');
  if(baseline&&typeof sourceRevision!=='string')throw Error('The baseline reload has no source revision');
  if(replacement?.edit)await decideReplacement(false);
  awaitingEdit=undefined;
  const origin=`http://127.0.0.1:${server.address().port}`;
  const current=await evaluate('({url:location.href,document:self.exactSessionDocument})');
  const destination=target===undefined&&current.url.startsWith(origin+'/')?current.url:
    new URL(target??'/',origin).href;
  if(!destination.startsWith(origin+'/'))throw Error('The recovery URL left the accepted publication');
  server.setPublication(join(dir,name));
  if(current.url===destination){
    await call('Page.reload');
  }else await call('Page.navigate',{url:destination});
  for(let n=0;n<500;n++){
    const frame=await evaluate(`(async()=>{
      const host=document.body?.sessionHost, found=self.exactSessionDocument;
      const ready=()=>found&&location.href===${JSON.stringify(destination)}&&
        found!==${JSON.stringify(current.document)}&&self.exactSessionDocument===found&&
        host&&document.body?.sessionHost===host;
      if(!ready())return null;
      await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
      return ready()?{document:found,at:host.frame().at}:null;
    })()`).catch(error=>{
      if(!documentMoved(error))throw error;
    });
    if(frame){
      documentId=frame.document;
      at=frame.at;
      booted=true;
      generation++;
      if(baseline){server.keepPublication();launchRevision=sourceRevision;}
      recoveryDocument=undefined;
      return at;
    }
    await new Promise(resolve=>setTimeout(resolve,10));
  }
  throw Error('The accepted publication did not reload');
}
async function recoverRefusal(lines){
  await restoring;
  if(!recoveryDocument)return;
  if(await evaluate('self.exactSessionDocument')!==recoveryDocument)return;
  emit({recoverEdit:true});
  const {value}=await lines.next();
  const {recover_edit:name,error}=JSON.parse(value);
  try{
    if(error)throw Error(error);
    await reloadEdit(name);
  }catch(failure){
    failure.recoveryPending=true;
    throw failure;
  }
}
try{
  server=await serve(join(dir,initialSite));
  const {executable,unavailable}=chromium();if(unavailable)throw Error(unavailable);
  // Fix rasterization before layout. Rescaling a screenshot can change text edges.
  const scale=authored?['--force-device-scale-factor=1']:[];
  browser=spawn(executable,['--headless=new',...scale,'--remote-debugging-pipe',`--user-data-dir=${join(dir,profile)}`,'--no-sandbox','--no-first-run','--disable-background-networking','--disable-renderer-backgrounding','--disable-background-timer-throttling','about:blank'],{stdio:['ignore','ignore','ignore','pipe','pipe']});
  exited=new Promise((resolve,reject)=>{browser.once('exit',resolve);browser.once('error',reject);});
  cdp=new Cdp(browser.stdio[3],browser.stdio[4]);
  cdp.listeners.push(restoreEdit);
  await fresh();
  emit({port:resources(),authored});
  const lines=createInterface({input:process.stdin,crlfDelay:Infinity})[Symbol.asyncIterator]();
  for await(const line of {[Symbol.asyncIterator]:()=>lines}){
    let receipt;
    try{
      const record=JSON.parse(line);
      if(record?.reload_edit){
        const {slot,url,baseline,source_revision}=record.reload_edit;
        const at=await reloadEdit(slot,url,baseline,source_revision);
        emit({editReloaded:at,port:server.address().port});
        continue;
      }
      if(record!=='close')await recoverRefusal(lines);
      if(record?.position===true||record?.position==='selection'){
        try{emit(await readPosition(record.position==='selection'));}catch(error){emit({error:String(error)});}
        continue;
      }
      if(typeof record?.begin_replay==='string'){
        await beginReplacement(record.begin_replay,false,record.source_revision);
        emit({replayReady:true,candidate_port:server.address().port});
        continue;
      }
      if(typeof record?.finish_replay==='boolean'){
        if(replacement?.edit||(!replacement&&record.finish_replay))
          throw Error('There is no checkpoint replay to settle');
        if(replacement)await decideReplacement(record.finish_replay);
        emit({replaySettled:true});
        continue;
      }
      if(record?.edit_decision){
        const {id,accept}=record.edit_decision;
        const decision=await decideEdit(id,accept);
        emit(decision);
        continue;
      }
      if(record.select_node){emit(await selectNode(record.select_node));continue;}
      if(booted&&record.published_site?.text_lines){
        const reply=await inspectLines(record.published_site);
        at=reply.at;
        emit(reply);
        continue;
      }
      if(record.type)receipt={};
      const result=await act(record,receipt);
      let offer_url;
      if(result.token_set||result.style_set)({at,url:offer_url}=await editFrame(record));
      else await recoverRefusal(lines);
      if(!authored&&!result.token_set&&!result.style_set&&booted&&!closing){at=(await evaluate(surface+'.frame()')).at;if(at.applied!==at.presented||record==='back')at=(await settle()).at;}
      if(result.token_set==='reopen'){
        emit({at,result:{Ok:result},offer:awaitingEdit.id,offer_url,candidate_port:server.address().port});
        continue;
      }
      emit({at,result:{Ok:result},offer:awaitingEdit?.id,offer_url,...receipt});
      if(closing)break;
    }catch(error){
      if(error instanceof InputRefusal)emit({inputRefusal:error.message,missingInput:error.missing,at,...receipt});
      else emit({error:String(error),at,recoveryPending:error.recoveryPending||undefined,staleSelection:error.staleSelection||undefined,...receipt});
    }
  }
}catch(error){emit({error:String(error)});process.exitCode=1;}
finally{try{await stop();}finally{process.stdin.destroy();}}
