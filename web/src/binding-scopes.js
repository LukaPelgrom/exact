const scopeNew=()=>({}),scopeRefs=new Map(),cacheRefs=new Map();
function scopeUse(kind,identity){(routeSeen.entries??=new Set()).add(kind+'|'+identity);}
function scopeKeep(identity,scope){if(scope)(routeSeen.children??=new Map()).set(identity,scope);}
function scopeCapture(identity,compute){const parent=routeSeen,scope=scopeNew();routeSeen=scope;try{return {value:compute(),scope};}finally{routeSeen=parent;scopeKeep(identity,scope);}}
