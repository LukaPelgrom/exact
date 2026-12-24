import {compareFrame} from './comparison.mjs';
// A DOM carrier for emitted pages. No mutation transitions live in this witness.
import vm from 'node:vm';
import assert from 'node:assert/strict';
import seeds from './saves-seeds.json';
import awaited from './saves-awaited.json';
import {mutateSeed} from './saves-browser.mjs';
export class Node {
  constructor(tag,document){this.tagName=tag;this.document=document;this.children=[];this.attrs={};this.dataset={};this.value='';this.selectionStart=0;this.selectionEnd=0;this.selectionDirection='none';}
  get isConnected(){return this===this.document.body||this.parentElement?.isConnected===true;}
  get selectionEnd(){return this._end;}
  set selectionEnd(end){
    this._end=end;
    if(this.selectionStart>end)this.selectionStart=end;
  }
  get value(){return this._value??'';}
  set value(v){if(v!==this._value){this._value=String(v);this.selectionStart=this.selectionEnd=this._value.length;this.selectionDirection='none';}}
  get firstElementChild(){return this.children[0]??null;}
  get nextElementSibling(){const a=this.parentElement.children;return a[a.indexOf(this)+1]??null;}
  get textContent(){return this.children.length?this.children.map(n=>n.textContent).join(''):this.text??'';}
  set textContent(v){this.text=String(v);this.children=[];}
  setAttribute(k,v){this.attrs[k]=String(v);if(k.startsWith('data-'))this.dataset[k.slice(5)]=String(v);}
  getAttribute(k){return this.attrs[k]??null;}
  insertBefore(n,cursor){n.remove();n.parentElement=this;const i=this.children.indexOf(cursor);if(i<0)this.children.push(n);else this.children.splice(i,0,n);}
  remove(){if(this.parentElement){const a=this.parentElement.children;a.splice(a.indexOf(this),1);this.parentElement=null;}}
  contains(n){return n===this||this.children.some(c=>c.contains(n));}
  // No node of this carrier is disabled or inert, which is all the control door asks.
  matches(){return false;}
  querySelectorAll(selector) {
    const tags = ['input', 'input,select', 'input,select,textarea'].includes(selector) ? selector.split(',') : null;
    const matches = tags ? n => tags.includes(n.tagName.toLowerCase())
      : selector === '[data-k]' ? n => n.dataset.k !== undefined
      : selector.includes('^=') ? n => n.dataset.testid?.startsWith('row-')
      : n => n.dataset.testid === selector.match(/=(?:"|')?([^\]"']+)/)?.[1];
    const rows = [];
    const visit = n => { if (matches(n)) rows.push(n); n.children.forEach(visit); };
    this.children.forEach(visit);
    return rows;
  }
  querySelector(selector){return this.querySelectorAll(selector)[0]??null;}
  focus(){this.document.activeElement=this;}
  blur(){if(this.document.activeElement===this)this.document.activeElement=this.document.body;}
  setSelectionRange(a,b,d){this.selectionStart=a;this.selectionEnd=b;this.selectionDirection=a===b&&d!=='none'?'forward':d;}
  addEventListener(type,run){this['on'+type]=run;}
  click(){this.onclick?.({stopPropagation(){}});}
  dispatchEvent(e){this['on'+e.type]?.({...e,target:this,stopPropagation(){}});}
}
const sorted=value=>JSON.parse(JSON.stringify(value));
export async function compare(payload,mutate=s=>s){
  const original=payload.html,html=mutate(original);assert.ok(html,'mutation publication is awaiting');
  if(mutate.seed)assert.notEqual(html,original,`${mutate.seed}: artifact must change`);
  const document={createElement(tag){return new Node(tag,this)},activeElement:null};
  const root=document.body=new Node('body',document);document.currentScript={parentNode:root,parentElement:root,replaceWith(){},remove(){}};
  document.querySelector=s=>root.querySelector(s);document.querySelectorAll=s=>root.querySelectorAll(s);
  const events=new Map(),tasks=new Map(),fetches=[],hooks=[];let taskId=0,clock=0;
  const context=vm.createContext({document,console,crypto,AbortController,DOMException,structuredClone,
    exactClockNow:()=>clock,
    addEventListener(name,f){events.set(name,f)},
    setTimeout(f){const id=++taskId;tasks.set(id,f);return id},clearTimeout(id){tasks.delete(id)},
    fetch(url,options){fetches.push({url,options});hooks.push({value:root.querySelector('[data-testid=saved0-value]')?.textContent,pending:root.querySelector('[data-testid=saved0-pending]')?.textContent});return new Promise((resolve,reject)=>options.signal.addEventListener('abort',()=>reject(new DOMException('scheduled failure','AbortError'))));},
  });
  for(const [,script] of html.matchAll(/<script>([\s\S]*?)<\/script>/g))vm.runInContext(script,context);
  const x=root.exact;assert.ok(x,'development door');if(!payload.automatic)x.deferLanding=true;
  async function pump(){for(let i=0;i<6;i++){await Promise.resolve();if(payload.automatic){const due=[...tasks];tasks.clear();for(const [,f]of due)f();}}}
  let oldRows=new Map(),at=0,held;
  async function check(verdict){await pump();const target=payload.expected[at++];
    const texts=Object.fromEntries(payload.ids.map(id=>[id,root.querySelector(`[data-testid=${id}]`)?.textContent]));
    const rows=root.querySelectorAll('[data-testid^=row-]');assert.equal(new Set(rows.map(n=>n.dataset.k)).size,rows.length,'distinct row identities');
    for(const n of rows){texts[n.dataset.testid]=n.textContent;if(oldRows.has(n.dataset.k))assert.equal(n,oldRows.get(n.dataset.k),'retained row');}oldRows=new Map(rows.map(n=>[n.dataset.k,n]));
    const n=root.querySelector('[data-testid=title]');
    const actual={verdict,released:x.work.splice(0),cancelled:x.cancelled.splice(0),deliveries:x.deliveries.splice(0).map(({ticket,verdict})=>({ticket,verdict})),texts,input:{value:n.value,selection:[n.selectionStart,n.selectionEnd,n.selectionDirection]},focus:document.activeElement?.dataset.testid??null};
    compareFrame(sorted(actual),target,`frame ${at-1}`);
    const work=payload.expected.slice(0,at).flatMap(f=>f.released);assert.equal(fetches.length,work.length,'carrier requests');
    work.forEach((w,i)=>{const {options:o,url}=fetches[i];assert.equal(url,w.url);assert.equal(o.redirect,'error');assert.equal(o.credentials,'omit');assert.equal(o.cache,w.method==='GET'?(w.forced?'reload':'default'):undefined);if(w.method==='GET'&&i>0){const f=payload.expected.slice(0,at).find(f=>f.released.some(r=>r.ticket===w.ticket));assert.equal(hooks[i].value,f.texts['saved0-value'],'refresh after commit');assert.equal(hooks[i].pending,f.texts['saved0-pending']);}});
  }
  await check('Accepted');
  for(const step of payload.steps){let verdict;
    if(step.action==='press'){root.querySelector(`[data-testid=${step.id}]`).click();verdict=x.verdict;}
    else if(step.action==='unhandled'){const n=root.querySelector('[data-testid=unhandled]');n.focus();n.value=step.value;n.dispatchEvent({type:'input'});assert.equal(n.value,step.value);verdict=x.verdict;}
    else if(step.action==='input'){const n=root.querySelector('[data-testid=title]');n.focus();n.value=step.value;n.setSelectionRange(...step.selection);n.dispatchEvent({type:'beforeinput'});n.dispatchEvent({type:'input'});verdict=x.verdict;}
    else if(step.action==='composition'){const n=root.querySelector('[data-testid=title]');n.focus();if(step.event==='marked'){n.value=step.value;n.dispatchEvent({type:'input',isComposing:true});}else if(step.event==='trailing')n.dispatchEvent({type:'input'});else{if(step.event==='compositionend')n.value=step.value;n.dispatchEvent({type:step.event,data:step.cancelled?'':step.value});}verdict=x.verdict;}
    else if(step.action==='hold'){held=root.querySelector(`[data-testid=${step.id}]`).onclick;verdict='Accepted';}
    else if(step.action==='held')verdict=held({stopPropagation(){}});
    else if(step.action==='reply')verdict=x.deliver(x.capabilities[step.ticket],step.reply);
    else if(step.action==='land')verdict=x.land();
    else if(step.action==='pagehide'){events.get('pagehide')({persisted:false});verdict=x.verdict;}
    else if(step.action==='clock'){clock=step.ms;verdict=x.verdict;}
    else if(step.action==='waiting')verdict=x.wait();
    else throw Error(`unknown step ${step.action}`);
    await check(verdict);
  }
}
if(import.meta.main){const payloads=await Bun.stdin.json(),failures=[];let checkpoints=0;const start=performance.now();for(const p of payloads){const waiting=awaited.find(n=>p.name===n+'-autofalse'||p.name===n+'-autotrue');let error;try{await compare(p);}catch(e){error=e;}if(waiting){if(!error)failures.push({name:p.name,error:'awaited comparison unexpectedly passed'});else console.info(`awaited ${waiting}: ${String(error)}`);}else if(error){failures.push({name:p.name,error:String(error),details:error.actual,expected:error.expected});}else if(process.argv[2]){try{const selected=process.argv[2]==='all'?seeds.filter(r=>!r.browser&&p.name===r.fixture+'-auto'+!!r.automatic):[seeds.find(r=>r.name===process.argv[2])];assert.ok(selected.length,'declared seed');for(const row of selected){const mutate=mutateSeed(row);assert.notEqual(mutate(p.html),p.html,'seed must change the emitted artifact');await assert.rejects(compare(p,mutate),`seed ${row.name} must be refused`);console.info('seed refused: '+row.name);}}catch(e){failures.push({name:p.name,error:String(e)});}}checkpoints+=p.expected.length;}console.log(JSON.stringify({schedules:payloads.length,checkpoints,ms:performance.now()-start,failures}));if(failures.length)process.exitCode=1;}
