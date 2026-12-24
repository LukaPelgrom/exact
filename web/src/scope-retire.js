function scopeRetire(old,next){const locals=new Map(),entries=new Map();
function diff(a,b,m){
if(a)for(const k of a)if(!b?.has(k))m.set(k,(m.get(k)||0)-1);
if(b)for(const k of b)if(!a?.has(k))m.set(k,(m.get(k)||0)+1);
}
function walk(a,b){
if(a===b)return;
diff(a?.locals,b?.locals,locals);
diff(a?.entries,b?.entries,entries);
if(a?.children)for(const [id,s]of a.children)walk(s,b?.children?.get(id));
if(b?.children)for(const [id,s]of b.children)if(!a?.children?.has(id))walk(null,s);
}
walk(old,next);
for(const [k,n]of locals){const c=(scopeRefs.get(k)||0)+n;if(c)scopeRefs.set(k,c);else{scopeRefs.delete(k);routeLocals.delete(k);}}
for(const [k,n]of entries){const c=(cacheRefs.get(k)||0)+n;if(c)cacheRefs.set(k,c);else{cacheRefs.delete(k);(k[0]==='b'?bindingCache:k[0]==='r'?regionCache:deriveCache).delete(k.slice(2));/*scope.entry.retired*/}}
}
