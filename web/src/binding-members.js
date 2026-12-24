function scopeCovered(identity,old,version,members){if(!old)return old;const inputs=version();if(inputs.length===old.memberInputs.length&&inputs.every((v,i)=>cacheEqual(v,old.memberInputs[i])))return old;const next=members(),live=new Set(next),removed=old.members.filter(key=>!live.has(key));const entry={...old,memberInputs:inputs,members:next,invalid:old.invalid||removed.length>0,scope:removed.length&&old.scope?scopePrune(old.scope,removed):old.scope};regionCache.set(identity,entry);return entry;}
function scopePrune(scope,removed){const paths=new Set(),locals=new Set(),owner=k=>k.slice(k.indexOf(',')+1,-1),path=k=>k.slice(k.indexOf('|')+1);for(const k of removed)(k[0]==='p'?paths:locals).add(k.slice(2));const cache=new Set(paths);for(const k of locals)cache.add(owner(k));function within(k,set){while(!set.has(k)){const i=k.lastIndexOf('],');if(i<0)return;k=k.slice(0,i+1)+']';}return true;}
function prune(a){
const b=scopeNew();
let changed=false;
if(a.locals)for(const k of a.locals)if(locals.has(k)||within(owner(k),paths))changed=true;else(b.locals??=new Set()).add(k);
if(a.entries)for(const k of a.entries)if(within(path(path(k)),cache))changed=true;else(b.entries??=new Set()).add(k);
if(a.children)for(const [id,child]of a.children){
if(within(path(id),paths)){changed=true;continue;}
const kept=prune(child);
(b.children??=new Map()).set(id,kept);
if(kept!==child){changed=true;if(id.startsWith('n'))b.entries?.delete('b|'+id);else{const entry=regionCache.get(id);if(entry)regionCache.set(id,{...entry,scope:kept,invalid:true});}}
}
return changed?b:a;
}
return prune(scope);}
