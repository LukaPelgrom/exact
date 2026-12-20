if(!r._hover)addEventListener('pageshow',restoreHover);
const hover=r._hover??={active:new Map(),queue:new Map(),removed:[]};
let retiredHover;
function retireHover(node,owner){
  const sample=hover.active.get(node);
  if(sample)(retiredHover??=[]).push({...sample,owns:owner?.()});
}
function releaseHover(){
  if(!retiredHover?.length)return;
  /* Retirement visits parents first. Pointer leaves run inside out. */
  for(const sample of retiredHover.reverse()){
    hover.active.delete(sample.node);
    hover.queue.delete(sample.node);
    hover.removed.push(sample);
  }
  retiredHover=undefined;
  hoverFrame();
}
function restoreHover(event){
  if(!event.persisted)return;
  if(hover.pending!==undefined)cancelAnimationFrame(hover.pending);
  flushHover(true);
}
function hoverFrame(){
  hover.pending??=requestAnimationFrame(()=>flushHover(false));
}
function flushHover(reset){
  const {active,queue,removed}=hover;
  hover.pending=undefined;
  if(reset||!r.isConnected){
    queue.clear();
    removed.push(...[...active.values()].reverse());
    active.clear();
  }
  if(removed.length){
    for(const {node,deliver,owns} of removed.splice(0)){
      if(r.isConnected&&(!owns||owns()))deliver({type:'pointerleave',target:node,stopPropagation(){}});
    }
  }else{
    const batch=[...queue.values()];
    queue.clear();
    for(const {node,deliver,event} of batch){
      if(node._retired||!r.contains(node))continue;
      const old=active.get(node);
      if(event.type==='pointerenter')active.set(node,{node,deliver});
      else active.delete(node);
      const result=deliver(event);
      if(result==='CommitRefused'||result==='Dropped'||result==='OwnerGone'){
        if(old)active.set(node,old);
        else active.delete(node);
      }
    }
  }
  if(removed.length||queue.size)hoverFrame();
}
function queueHover(node,deliver,event){
  const {active,queue}=hover;
  if(node._retired||!r.contains(node)||event.pointerType==='touch'&&(event.type!=='pointerleave'||!active.has(node)))return;
  const enter=event.type==='pointerenter';
  if(enter===active.has(node))return queue.delete(node);
  queue.set(node,{node,deliver,event});
  hoverFrame();
}
