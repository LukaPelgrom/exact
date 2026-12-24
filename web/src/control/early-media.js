/*control.sources{*/
const renew=list=>{for(const {target} of list)target._load={};};
const sources=r._sources=new MutationObserver(renew);
sources.observe(r,{subtree:true,attributeFilter:['src']});
/*}else{*//*}control.sources*/
for(const type of /*control.types*/)r.addEventListener(type,e=>{
  const log=r./*control.log*/;
  if(!log)return;
  /*control.sources{*/renew(sources.takeRecords());/*}else{*//*}control.sources*/
  const n=e.target/*control.load*//*control.read*/;
  /*control.choice*/
  const send=refused=>{
    /*control.sources{*/renew(sources.takeRecords());/*}else{*//*}control.sources*/
    /*control.chosen*/
    if(!refused/*control.sources{*/&&n._load===load/*}else{*//*}control.sources*//*control.undone*/){
      /*control.values*/
      /*control.hold*/
      n.dispatchEvent(e);
    }
    /*control.free*/
  };
  /*control.sample*/
  /*control.push*/
},true);
