function publicPath(path){
  return !path.some(key=>privateKey.test(key));
}
const captures=new Map();
function disposePaths(){
  captures.delete(this.key);
}
function watchPaths(entry){
  entry.addEventListener?.('dispose',disposePaths,{once:true});
  return entry.key;
}
/*continuation{*/regionSetup.push(()=>{
  const depart=regionState.depart;
  if(depart?.paths&&depart.source.index>=0)captures.set(watchPaths(depart.source),depart.paths);
});/*}else{*//*}continuation*/
function savePaths(fields){
  const key=watchPaths(historyEntry()),prior=captures.get(key);
  captures.set(key,{...prior,...fields});
  const {focus/*route-scroll{*/,scroll/*}else{*//*}route-scroll*/}=fields;
  if(focus&&!publicPath(focus))fields={...fields,focus:[],focusVisit:null,focusFrame:null};
  /*route-scroll{*/if(scroll)fields.scroll={...scroll,nodes:scroll.nodes.filter(([path])=>publicPath(path))};/*}else{*//*}route-scroll*/
  try{writeRecord(fields);}catch(error){
    if(prior)captures.set(key,prior);else captures.delete(key);
    throw error;
  }
}
const entryPaths=()=>Object.assign(Object.create(current()),captures.get(historyEntry().key));
