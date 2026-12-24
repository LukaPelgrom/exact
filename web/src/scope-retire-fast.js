if(!old){
  function addAll(s){
    if(s.locals)for(const k of s.locals)scopeRefs.set(k,(scopeRefs.get(k)||0)+1);
    if(s.entries)for(const k of s.entries)cacheRefs.set(k,(cacheRefs.get(k)||0)+1);
    if(s.children)for(const c of s.children.values())addAll(c);
  }
  if(next)addAll(next);
  return;
}
