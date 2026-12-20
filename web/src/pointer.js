const pointerHandlers=new WeakMap();
let activePointer;
function retirePointer(node){
  if(activePointer?.node!==node)return;
  const {id,listeners}=activePointer;
  activePointer=null;
  listeners.abort();
  if(node.hasPointerCapture(id))node.releasePointerCapture(id);
}
function trackPointer(node,handlers,start){
  const id=start.pointerId,listeners=new AbortController();
  const options={signal:listeners.signal};
  activePointer={node,id,listeners};
  handlers.suppress=null;
  function sample(e){
    if(e.pointerId!==id)return;
    if(e.currentTarget===window&&(e.target===node||e.composedPath().includes(node)))return;
    if(e.type==='lostpointercapture'&&e.target!==node)return;
    const moving=e.type==='pointermove';
    const cancelled=!moving&&e.type!=='pointerup';
    if(handlers.suppress!==id&&(cancelled||Math.hypot(e.clientX-start.clientX,e.clientY-start.clientY)>4)){
      handlers.suppress=id;
      if(moving)node.setPointerCapture(id);
    }
    if(moving)return handlers.pointermove?.(e);
    try{
      handlers.pointerup(e);
    }finally{
      retirePointer(node);
    }
  }
  for(const type of ['pointermove','pointerup','pointercancel']){
    node.addEventListener(type,sample,options);
    window.addEventListener(type,sample,{capture:true,...options});
  }
  node.addEventListener('lostpointercapture',sample,options);
  r.addEventListener('exact-retire',()=>retirePointer(node),options);
}
function attachPointer(node,type,run){
  let handlers=pointerHandlers.get(node);
  if(!handlers){
    handlers={};
    pointerHandlers.set(node,handlers);
  }
  handlers[type]=run;
  node.addEventListener(type,e=>{
    if(!e.isPrimary||node._retired||activePointer)return;
    if(!handlers.paired||type==='pointermove')return run(e);
    if(type!=='pointerdown'||e.button!==0)return;
    trackPointer(node,handlers,e);
    run(e);
  });
  if(handlers.paired||!handlers.pointerdown||!handlers.pointerup)return;
  handlers.paired=true;
  node.addEventListener('click',e=>{
    if(e.detail&&handlers.suppress===e.pointerId){
      handlers.suppress=null;
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  },true);
}
