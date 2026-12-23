// A browser fetches a lazy image up to 2,500px before it shows
// (https://web.dev/articles/browser-level-image-lazy-loading#distance-from-viewport_thresholds).
// Rows past the band have no element, so idle time fetches their images from that distance.
function windowImages(state){
  if(state.idle)return;
  state.idle=true;
  (globalThis.requestIdleCallback??setTimeout)(()=>{
    state.idle=false;
    const {node,rows,port,offset,end,images:held}=state;
    if(windowLists.get(node)!==state||rows!==state.next||document.hidden||navigator.connection?.saveData||
      !port.clientHeight||!node.isConnected||node.closest('[inert]'))return;
    // Dense rows are cheap to fetch late. Cap the work of one pass.
    const last=Math.min(rows.length,end+24,state.rowAt(offset+port.clientHeight+2500)+1);
    state.images=new Map();
    for(let i=end;i<last;i++){
      const row=rows[i];
      if(!row._w)continue;
      const item=row._w.src.at(row._i),old=held?.get(row.key);
      state.images.set(row.key,old&&windowSameItem(old.item,item)?old:{item,fetched:windowFetch(row)});
    }
  });
}
// An update can wrap or decode an unchanged item again.
function windowSameItem(a,b){
  return a===b||Array.isArray(a)&&Array.isArray(b)&&a.length===b.length&&a.every((value,i)=>value===b[i]);
}
function windowFetch(row){
  const fetched=[],built=row._r,visit=item=>{
    // A nested list fetches its own images. A browser fetches no lazy image without a box.
    if(item.windowPitch||/display:none/.test(item.attrs?.style))return;
    if(item.tag==='img'&&item.attrs.src){
      const image=new Image();
      image.fetchPriority='low';
      for(const name of ['crossorigin','referrerpolicy','sizes','srcset','src'])
        if(item.attrs[name]!=null)image.setAttribute(name,item.attrs[name]);
      fetched.push(image);
    }
    item.children?.forEach(visit);
  };
  try{visit(windowResolve(null,row));}
  catch{/* The row reports its error when it mounts. */}
  finally{if(!built){/*control.release-scope*/windowClearStub(row);}}
  return fetched;
}
