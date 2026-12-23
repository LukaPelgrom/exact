let open=[],tab;
root.addEventListener('beforetoggle',({target,newState})=>{
    open=open.filter(p=>p!==target);
    if(newState==='open')open.push(target);
},true);
root.addEventListener('keydown',e=>{tab=e.key==='Tab'&&!e.ctrlKey&&!e.metaKey&&!e.isComposing&&e;},true);
root.addEventListener('keyup',()=>{tab=null;},true);
root.addEventListener('focusout',e=>{
    const pressed=tab&&tab.target===e.target&&!tab.eventPhase&&!tab.defaultPrevented&&(!tab.altKey||e.relatedTarget),layer=node=>open.findLastIndex(p=>p.contains(node))+1;
    open=open.filter(p=>p.matches(':popover-open'));
    tab=null;
    if(pressed)open.slice(layer(e.relatedTarget),layer(e.target)).find(p=>p.popover==='auto'&&p.role==='menu')?.hidePopover();
},true);
