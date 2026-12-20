/*journal{*/let cacheUndo;
function cacheTrack(cache){
  const set=cache.set.bind(cache),remove=cache.delete.bind(cache);
  cache.set=(key,value)=>{save(key,value);return set(key,value)};
  cache.delete=key=>{save(key);return remove(key)};
  function save(key,value){if(cacheUndo){const old=cache.get(key);if(old!==value)cacheUndo.push([old===undefined?remove:set,key,old])}}
  return cache
}
function cacheRefuse(){if(cacheUndo)for(const [undo,key,value]of cacheUndo.reverse())undo(key,value);cacheUndo=null}/*}else{*//*}journal*//*commit-blur{*/
function routeFieldEvent(e,run){
  /*journal{*/if(!cacheUndo||routeBlur.field!==e.target||routeBlur.undo)return run(e);
  /*leaves{*/const pending=leafPaint;
  leafPaint=new Map();
  /*}else{*//*}leaves*//*scopes{*/const seen=routeSeen;
  /*}else{*//*}scopes*/routeBlur.undo=cacheUndo;
  cacheUndo=null;
  try{return run(e)}finally{
    if(cacheUndo){
      /*leaves{*/for(const [node,row]of leafPaint)pending.set(node,row);
      /*}else{*//*}leaves*//*scopes{*/(routeBlur.undo.via??=[]).push(seen);
      /*}else{*//*}scopes*/for(const op of cacheUndo)routeBlur.undo.push(op)
    }
    /*scopes{*/else routeSeen=seen;
    /*}else{*//*}scopes*//*leaves{*/leafPaint=pending;
    /*}else{*//*}leaves*/cacheUndo=routeBlur.undo;
    routeBlur.undo=null;
  }/*}else{*/if(routeBlur.field!==e.target)return run(e);
  routeBlur.enter=true;
  try{return run(e)}finally{routeBlur.enter=false}/*}journal*/
}/*}else{*//*}commit-blur*/
