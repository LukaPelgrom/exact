let regionScope;
function turn(...a){
  if(traversing==='link'&&turn.waits?.arrival)return 'Deferred';
  const v=regionTurn(...a),p=v==='CommitRefused'&&turn.error?.regionPending;
  /*field-retry{*/if(routeBlur.field&&(p||v==='Accepted'))routeBlur.steps.push(()=>turn(...a));/*}else{*//*}field-retry*/
  if(!p)return v;
  /*field-retry{*/if(routeBlur.field){routeBlur.pending={regionPending:p,again:routeBlur.steps};return v;}/*}else{*//*}field-retry*/
  const slot=traversing?'arrival':'action',token=Symbol();
  turn.waits={...turn.waits,[slot]:{token,a,/*field-retry{*/again:turn.error.again??routeBlur.retry,/*}else{*//*}field-retry*/href:location.href,tr:traversing}};
  /*field-retry{*/delete turn.error.again;/*}else{*//*}field-retry*/
  regionWait(p,slot,token);
  return 'Deferred';
}
function regionWait(p,slot,token){
  function resume(loaded){
    const wait=turn.waits?.[slot];
    if(wait?.token!==token)return;
    const {a,again,href,tr}=wait;
    delete turn.waits[slot];
    if(tr===true&&href!==location.href||!loaded&&!(tr&&again))return;
    /*field-retry{*/routeBlur.retry=loaded?again:[];/*}else{*/if(tr===true)return turn.receive({navigationType:'traverse'});/*}field-retry*/
    if(tr)traversing=tr;
    try{if(turn(...a)==='Deferred')return}finally{/*field-retry{*/routeBlur.retry=null;/*}else{*//*}field-retry*/if(tr)traversing=false}
    /*field-retry{*/if(tr===true&&historyEntry().key===routeBlur.restore)routeRestore();/*}else{*//*}field-retry*/
  }
  p.then(()=>resume(true),e=>{resume(false);console.error(e)});
}
if(globalThis.navigation)globalThis.navigation.addEventListener('currententrychange',e=>{
  if(e.navigationType&&!(e.navigationType==='replace'&&e.from?.key===historyEntry().key&&(publishing||e.from.url===location.href)))turn.waits=null;
},true);
else addEventListener('popstate',()=>{turn.waits=null},true);
addEventListener('pagehide',({persisted})=>{
  const resume=persisted&&!!turn.waits?.arrival;
  turn.waits=null;
  if(resume)addEventListener('pageshow',event=>{
    if(event.persisted)turn.receive({navigationType:'traverse'});
  },{once:true});
});
