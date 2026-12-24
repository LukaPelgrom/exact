const refNames=['aria-controls','aria-describedby','aria-labelledby','aria-activedescendant','popovertarget','commandfor','data-transformdragfor'/*interest{*/,'data-exact-interestfor'/*}else{*//*}interest*/];
const refAttrs=refNames.map(name=>'data-exact-ref-'+name);
const refSelector=refAttrs.map(name=>'['+name+']').join(',');

// Covered visits keep their own fields. Unscoped commands and public IDs
// belong to a single live mount, even if Back still owns hidden copies.
function liveTargets(nodes){
  if(nodes.size<2)return nodes;
  return new Set([...nodes].filter(node=>!node.closest('[data-route-top="false"][inert]')));
}
function mountedTarget(id,key){
  const group=focusTargets.get(id);
  if(!group||!r.isConnected)return;
  const targets=focusRowTargets(group.rows,key)??liveTargets(group.nodes);
  if(targets.size!==1)return;
  const node=targets.values().next().value;
  if(r.getRootNode().getElementById(node.id)===node)return node;
}
function mountedDialog([command,id],key){
  refreshFocusRecords(focusObserver.takeRecords());
  const node=mountedTarget(id,key);
  if(!(node instanceof HTMLDialogElement)||node.matches(':popover-open'))return;
  if(command==='showModal'&&!node.open)node.showModal();
  else if(command==='close'&&node.open)node.close();
}

// Public IDs address unique mounts. Keep the row ID for when a second copy appears.
const scopedIds=new WeakMap();
function mountedIds(){
  const root=r.getRootNode();
  for(const [id,{nodes}] of focusTargets){
    const live=liveTargets(nodes);
    const target=live.size===1?live.values().next().value:null;
    for(const node of nodes){
      const scoped=scopedIds.get(node);
      if(scoped&&node!==target){node.id=scoped;scopedIds.delete(node);}
    }
    if(target&&focusRows.get(target)?.[0]&&target.id!==id&&!root.getElementById(id)){
      scopedIds.set(target,target.id);
      target.id=id;
    }
  }
}

function mountedReferences(records){
  if(records.length&&!records.some(record=>record.type==='attributes'||
    [...record.addedNodes,...record.removedNodes].some(node=>node.nodeType===1)))return;
  refreshFocusRecords(focusObserver.takeRecords());
  mountedIds();
  for(const node of r.querySelectorAll(refSelector)){
    for(const [i,attr] of refAttrs.entries()){
      const raw=node.getAttribute(attr);
      if(raw===null)continue;
      const ids=raw.match(/[^\t\n\f\r ]+/g)??[];
      const names=[];
      for(const id of ids){
        const target=mountedTarget(id,node.dataset.k?.replace(/^n[0-9]+/,''));
        if(!target)break;
        names.push(target.id);
      }
      const name=refNames[i];
      if(!ids.length||names.length!==ids.length||i>=3&&ids.length>1)node.removeAttribute(name);
      else if(node.getAttribute(name)!==names.join(' '))node.setAttribute(name,names.join(' '));
    }
  }
  for(const {target,attributeName} of records){
    const index=refAttrs.indexOf(attributeName);
    if(index>=0&&!target.hasAttribute(attributeName))target.removeAttribute(refNames[index]);
  }
}
new MutationObserver(mountedReferences).observe(r,{subtree:true,childList:true,attributes:true,attributeFilter:['id','inert','data-route-top',...refAttrs]});
mountedReferences([]);
