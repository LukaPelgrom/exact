let routeSplitPane, routeSplitShown=false, routeSplitProject/*split-inert{*/, routeSplitAuthored=false/*}else{*//*}split-inert*/;
/*split-decl{*/const routeSplitNodes=new Map(),routeSplitPanes=[];let routeSplitHostEl=null,routeSplitMeasuredW=null,routeSplitRo=null;
function routeSplitObserve(host){
  if(host===routeSplitHostEl)return;
  routeSplitRo?.disconnect();
  routeSplitHostEl=host;
  routeSplitMeasuredW=null;
  if(typeof ResizeObserver==='function'){
    routeSplitRo??=new ResizeObserver(entries=>{
      const e=entries[entries.length-1];
      const w=e?.contentBoxSize?.[0]?.inlineSize??routeSplitHostEl.clientWidth;
      if(w!==routeSplitMeasuredW){routeSplitMeasuredW=w;routeSplitDeclCommit();}
    });
    routeSplitRo.observe(host);
  }
}
function routeSplitWidth(){
  return routeSplitMeasuredW??((routeSplitHostEl??r).clientWidth||0);
}
function routeSplitCleanup(){if(routeSplitRo){routeSplitRo.disconnect();routeSplitRo=null;}routeSplitHostEl=null;routeSplitMeasuredW=null;}
const splitStyle=node=>/*split-form{*/node instanceof HTMLFormElement?Reflect.get(HTMLElement.prototype,'style',node):/*}else{*//*}split-form*/node.style;
/*split-resize{*/const routeSplitUserW=new Map(),routeSplitKept=new WeakMap();let routeSplitRail=null;
function routeSplitStorageKey(name){return routeSplitKeyPrefix+(typeof routeEmbedStorageKey==='string'&&routeEmbedStorageKey?routeEmbedStorageKey+':':'')+name;}
function routeSplitLoadW(name,defW){
  if(routeSplitUserW.has(name))return routeSplitUserW.get(name);
  let v=defW;
  try{const raw=localStorage.getItem(routeSplitStorageKey(name));if(raw!==null){const n=Number(raw);if(Number.isFinite(n)&&n>0)v=n;}}catch{}
  routeSplitUserW.set(name,v);
  return v;
}
function routeSplitSaveW(name,w){
  routeSplitUserW.set(name,w);
  try{localStorage.setItem(routeSplitStorageKey(name),String(Math.round(w)));}catch{}
  routeSplitDeclCommit();
}
function routeSplitRestore(node){
  const kept=routeSplitKept.get(node);
  if(kept)for(const [name,value]of kept)splitStyle(node).setProperty(name,value);
}
function routeSplitClamp(pref,spec,w,otherSum){
  const lo=spec[2],hi=Math.max(lo,Math.min(spec[3],w-otherSum-240));
  return Math.max(lo,Math.min(hi,pref));
}
function routeSplitSyncRail(host,activeCols,w,fold){
  if(fold||!activeCols.length){
    routeSplitRail?.remove();
    return;
  }
  if(routeSplitRail?.parentElement!==host){
    routeSplitRail?.remove();
    routeSplitRail=document.createElement('div');
    routeSplitRail.dataset.routeSplitRail='';
    host.appendChild(routeSplitRail);
  }
  const keep=new Set();
  for(const col of activeCols){
    keep.add(col.name);
    let sep=Array.from(routeSplitRail.children).find(n=>n.dataset.routeSplitSep===col.name);
    if(!sep){
      sep=document.createElement('div');
      sep.dataset.routeSplitSep=col.name;
      sep.setAttribute('role','separator');
      sep.setAttribute('aria-orientation','vertical');
      sep.tabIndex=0;
      const direction=()=>getComputedStyle(host).direction==='rtl'?-1:1;
      const resize=width=>routeSplitSaveW(col.name,routeSplitClamp(width,col.spec,routeSplitWidth(),sep._otherSum));
      sep.addEventListener('pointerdown',e=>{
        if(e.button!==0)return;
        e.preventDefault();
        sep.setPointerCapture?.(e.pointerId);
        const startX=e.clientX,startW=sep._curW,sign=direction();
        const onMove=ev=>resize(startW+sign*(ev.clientX-startX));
        const onUp=ev=>{
          sep.releasePointerCapture?.(ev.pointerId);
          sep.removeEventListener('pointermove',onMove);
          sep.removeEventListener('pointerup',onUp);
          sep.removeEventListener('pointercancel',onUp);
        };
        sep.addEventListener('pointermove',onMove);
        sep.addEventListener('pointerup',onUp);
        sep.addEventListener('pointercancel',onUp);
      });
      sep.addEventListener('keydown',e=>{
        const step=(e.shiftKey?64:16)*direction();
        let next;
        if(e.key==='ArrowLeft')next=sep._curW-step;
        else if(e.key==='ArrowRight')next=sep._curW+step;
        else if(e.key==='Home')next=col.spec[2];
        else if(e.key==='End')next=col.spec[3];
        else if(e.key==='Enter')next=col.spec[0];
        else return;
        e.preventDefault();
        resize(next);
      });
      sep.addEventListener('dblclick',()=>resize(col.spec[0]));
      routeSplitRail.appendChild(sep);
    }
    sep._curW=col.curW;
    sep._otherSum=col.otherSum;
    sep.setAttribute('aria-valuemin',String(col.spec[2]));
    sep.setAttribute('aria-valuemax',String(Math.max(col.spec[2],Math.min(col.spec[3],w-col.otherSum-240))));
    sep.setAttribute('aria-valuenow',String(Math.round(col.curW)));
    sep.style.insetInlineStart=col.endOffset+'px';
  }
  for(const child of Array.from(routeSplitRail.children)){
    if(!keep.has(child.dataset.routeSplitSep))child.remove();
  }
}/*}else{*//*}split-resize*/
/*}else{*//*}split-decl*/
/*split-modal{*/const routeSplitModals=new Map();let routeSplitBlocked=false;
function routeSplitModal(){
  const selected=new Set(nav.stack.slice(1).map(visit=>String(visit[0])));
  let blocked=false;
  for(const [node,visit]of routeSplitModals){
    if(!node.isConnected)routeSplitModals.delete(node);
    else if(selected.has(visit))blocked=true;
  }
  if(!blocked){
    for(let i=1;i<nav.stack.length;i++){
      const pr=routeRows.find(r=>r.name===nav.stack[i][1])?.presentation;
      if(pr==='sheet'||pr==='fullscreen'||(pr==='modalOnCompact'&&/*split-decl{*/routeSplitWidth()<600/*}else{*/typeof matchMedia==='function'&&matchMedia('(max-width:599px)').matches/*}split-decl*/)){blocked=true;break;}
    }
  }
  return blocked;
}
/*}else{*//*}split-modal*/
/*split-reading{*/let routeSplitMeasuring=false;/*}else{*//*}split-reading*/
/*split-position{*/let routeSplitActive,routeSplitRetained;
function routeSplitKeep(pane){
  routeSplitRetained=pane===routeSplitActive?pane:undefined;
  routeSplitActive=pane;
}
/*}else{*//*}split-position*/
/*split-bound{*/function routeWidth(value){
  const n=Number(value);
  return n>0&&Number.isFinite(n)?n:0;
}
/*}else{*//*}split-bound*/function routeSplitRemember(node,row){
  /*split-modal{*/const modal=row.attrs['data-route-modal'];
  if(modal!==undefined)routeSplitModals.set(node,modal);/*}else{*//*}split-modal*/
  /*split-decl{*/const visit=row.attrs['data-exact-visit'];
  if(visit!==undefined)routeSplitNodes.set(Number(visit),node);/*}else{*//*}split-decl*/
  /*split-reading{*/if(routeSplitMeasuring)$work.splitRows=($work.splitRows||0)+1;/*}else{*//*}split-reading*/
  if(row.split){
    routeSplitPane=node;
    routeSplitProject=row.splitProject;
    /*split-inert{*/routeSplitAuthored=row.attrs.inert==='';/*}else{*//*}split-inert*/
  }else if(routeSplitPane===node){
    routeSplitPane=undefined;
    /*split-inert{*/routeSplitAuthored=false;/*}else{*//*}split-inert*/
  }
}
function routeSplitInert(pane,next){
  /*split-inert{*/next=next||routeSplitAuthored;/*}else{*//*}split-inert*/
  if(pane.inert===next)return;
  if(next){
    const active=/*split-embed{*/r.getRootNode()/*}else{*/document/*}split-embed*/.activeElement;
    if(active&&pane.contains(active))active.blur?.();
  }
  pane.inert=next;
  routeSettleInput(pane);
  /*split-control{*/if(next)controlInside(pane,controlEnd);/*}else{*//*}split-control*/
}
function routeSplitCommit(){
  /*split-decl{*/routeSplitDeclCommit();/*}else{*//*}split-decl*/
  const pane=routeSplitPane;
  /*split-modal{*/const modal=routeSplitModal();/*}else{*//*}split-modal*/
  if(!pane?.isConnected){
    routeSplitPane=routeSplitProject=undefined;
    /*split-decl{*/routeSplitShown=routeSplitPanes.length>0;/*}else{*/routeSplitShown=false;/*}split-decl*/
    /*split-position{*/routeSplitKeep(undefined);/*}else{*//*}split-position*/
    return;
  }
  const top=pane.dataset.routeTop==='true';
  /*split-bound{*/const width=pane.dataset.routeWidth;
  if(width&&pane.parentElement.style.getPropertyValue('--route-width')!==width+'px')
    pane.parentElement.style.setProperty('--route-width',width+'px');
  /*}else{*//*}split-bound*/routeSplitShown=top||/*split-bound{*/!!width||/*}else{*//*}split-bound*/routeSplitMedia.matches;
  /*split-position{*/routeSplitKeep(routeSplitShown?pane:undefined);/*}else{*//*}split-position*/
  /*split-modal{*/routeSplitBlocked=!top&&modal;/*}else{*//*}split-modal*/
  routeSplitInert(pane,!routeSplitShown/*split-modal{*/||routeSplitBlocked/*}else{*//*}split-modal*/);
}
function routeSplitView(key,shown,read){
  /*split-scopes{*/const id='split|'+key,owner=routeSeen;
  let current=scopeCapture(id,()=>read(shown));
  return {children:current.value,splitProject:()=>{
    const previous=routeSeen;
    routeSeen=scopeNew();
    let next;
    try{next=scopeCapture(id,()=>read(true));}finally{routeSeen=previous;}
    scopeRetire(current.scope,next.scope);
    owner.children.set(id,next.scope);
    current=next;
    return next.value;
  }};/*}else{*/return {children:read(shown),splitProject:()=>read(true)};/*}split-scopes*/
}
routeSplitMedia.addEventListener('change',({matches})=>{
  const pane=routeSplitPane;
  if(!pane?.isConnected||pane.dataset.routeTop==='true'||/*split-bound{*/pane.dataset.routeWidth||/*}else{*//*}split-bound*/matches===routeSplitShown)return;
  /*split-position{*/routeScrollResize(()=>{/*}else{*//*}split-position*/
  if(matches&&routeSplitProject){
    /*split-reading{*/$work.splitRegions=($work.splitRegions||0)+1;
    routeSplitMeasuring=true;
    try{/*}else{*//*}split-reading*/
    patch(pane,routeSplitProject());
    /*split-reading{*/}finally{routeSplitMeasuring=false;}/*}else{*//*}split-reading*/
  }
  routeSplitShown=matches;
  /*split-position{*/routeSplitKeep(matches?pane:undefined);if(!matches)routeScrollFinishList(pane);/*}else{*//*}split-position*/
  routeSplitInert(pane,!matches/*split-modal{*/||routeSplitBlocked/*}else{*//*}split-modal*/);
  /*split-position{*/});/*}else{*//*}split-position*/
});
/*split-decl{*/function routeSplitDeclCommit(){
  routeSplitPanes.length=0;
  const stack=nav.stack;
  for(const [id,node]of routeSplitNodes)if(!node.isConnected)routeSplitNodes.delete(id);
  const root=routeSplitNodes.get(stack.find(([id])=>routeSplitNodes.has(id))?.[0]),host=root?.parentElement??r;
  /*split-tabs{*/const current=new Set(stack.map(([id])=>id));
  for(const [id,node]of routeSplitNodes)if(node.dataset.routeTop==='false'&&!current.has(id)){
    delete node.dataset.routeList;
    delete node.dataset.routeMin;
    routeSplitInert(node,true);
  }/*}else{*//*}split-tabs*/
  routeSplitObserve(host);
  const w=routeSplitWidth(),fold=/*split-fold{*/routeFoldMedia.matches/*}else{*/false/*}split-fold*/;
  const modal=typeof routeSplitModal==='function'&&routeSplitModal();
  const cols=new Array(stack.length).fill(0);
  if(!modal){
    let col=0,prevBase=-1;
    const colOwner=[-1,-1,-1];
    for(let i=0;i<stack.length;i++){
      const rIdx=routeRows.findIndex(x=>x.name===stack[i][1]);
      if(i>0&&rIdx>=0&&prevBase>=0&&col<2){
        const rRow=routeRows[rIdx],prevSpec=routeSplits[routeRows[prevBase]?.name];
        const isDesc=Array.isArray(rRow.anc)&&rRow.anc.includes(prevBase);
        if(prevSpec&&isDesc&&(fold||w>=prevSpec[1])&&colOwner[col]===prevBase)col++;
      }
      cols[i]=col;
      if(colOwner[col]<0)colOwner[col]=rIdx;
      prevBase=rIdx;
    }
  }
  const maxCol=cols.length?Math.max(...cols):0;
  const hasEmpty=!!root?.matches(':has(~[data-route-split-empty])');
  const widths=new Map();
  for(let i=0;i<stack.length;i++){
    const spec=routeSplits[stack[i][1]];
    if(spec&&!modal&&(fold||w>=spec[1])&&(i===stack.length-1?hasEmpty:cols[i]<maxCol))
      widths.set(i,/*split-resize{*/spec[2]||/*}else{*//*}split-resize*/spec[0]);
  }
  /*split-resize{*/
  let total=0;
  for(const min of widths.values())total+=min;
  for(const [i,min]of widths){
    const name=stack[i][1],spec=routeSplits[name];
    if(!spec[3])continue;
    const width=routeSplitClamp(routeSplitLoadW(name,spec[0]),spec,w,total-min);
    widths.set(i,width);
    total+=width-min;
  }
  /*}else{*//*}split-resize*/
  let offset=0;
  /*split-resize{*/const activeCols=[];/*}else{*//*}split-resize*/
  for(let i=0;i<stack.length;i++){
    const node=routeSplitNodes.get(stack[i][0]);
    if(!node)continue;
    const isTop=i===stack.length-1,c=cols[i],name=stack[i][1],spec=routeSplits[name];
    node.dataset.routeCol=String(c);
    const colW=widths.get(i),list=colW!==undefined;
    if(list||isTop&&spec){
      node.dataset.routeList=String(spec[0]);
      node.dataset.routeMin=String(spec[1]);
    }else{
      delete node.dataset.routeList;
      delete node.dataset.routeMin;
    }
    if(list&&fold&&maxCol>=2&&c===0)node.dataset.routeSplitFoldHide='';
    else delete node.dataset.routeSplitFoldHide;
    const style=splitStyle(node);
    if(list){
      style.setProperty('--exact-col-offset',offset+'px');
      style.setProperty('--exact-col-width',colW+'px');
      offset+=colW;
      /*split-resize{*/if(spec[3])activeCols.push({name,spec,curW:colW,otherSum:total-colW,endOffset:offset});/*}else{*//*}split-resize*/
      routeSplitPanes.push(node);
    }else if(isTop)style.setProperty('--exact-detail-offset',offset+'px');
    routeSplitInert(node,!list&&!isTop);
  }
  splitStyle(host)?.setProperty('--exact-detail-offset',offset+'px');
  routeSplitShown=routeSplitPanes.length>0;
  /*split-resize{*/for(const node of [host,...routeSplitNodes.values()]){
    const style=splitStyle(node);
    if(style)routeSplitKept.set(node,['--exact-col-offset','--exact-col-width','--exact-detail-offset'].map(name=>[name,style.getPropertyValue(name)]));
  }
  routeSplitSyncRail(host,activeCols,w,fold);/*}else{*//*}split-resize*/
}
/*split-fold{*/routeFoldMedia.addEventListener('change',routeSplitDeclCommit);/*}else{*//*}split-fold*//*}else{*//*}split-decl*/
