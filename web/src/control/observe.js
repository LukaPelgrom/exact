/*control.enter*/
let keyTarget;
const observeGesture=e=>{
  if(!(e.target instanceof Node)||!r.contains(e.target)||r._log)return;
  if(e.type==='keydown'){
    if(e.key?.startsWith('Arrow')&&e.target.role==='tab'&&!e.composedPath().some(n=>n.hasAttribute?.('data-exact-key')))return;
    keyTarget=e.target;
  }else if(e.type==='beforeinput'&&keyTarget===e.target){
    keyTarget=null;return;
  }
  if(e.type==='compositionend'&&!e.target._input)return;
  if(e.type==='click'&&!e.target.closest?.('button,[data-control-press]'))return;
  /*control.arguments*/
  controlSnapshot(e,/*control.fields*/);
};
for(const type of /*control.gesture-events*/)addEventListener(type,observeGesture,true);
addEventListener('keyup',()=>{keyTarget=null;/*control.forget-enter*/},true);
addEventListener('input',e=>{
  const n=e.target;
  if(r._log||!(n instanceof Node)||!r.contains(n))return;
  /*control.choice-peers*/
  if(n._control===2&&n._input){
    queueMicrotask(()=>{if(!e._controlRead&&n.isConnected)n.oninput?.(e);});
  }
},true);
const observeDocument=e=>{
  if(e.target!==document&&e.type!=='pagehide')return;
  if(r._log)r._sample?.();
  else if(e.type==='pagehide'){
    const fields=[...r.querySelectorAll('/*control.targets*/')].filter(n=>n._control&&!n._replay);
    for(const n of fields)n._replay=true;
    try{controlSnapshot({type:e.type});}finally{for(const n of fields)n._replay=false;}
  }else controlSnapshot(e);
};
for(const type of ['DOMContentLoaded','load','pagehide'])addEventListener(type,observeDocument,true);
