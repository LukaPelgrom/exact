r.addEventListener('pointerdown',event=>{
  const target=event.target,scope=target.closest?.('[data-exact-retain-focus]');
  if(scope&&r.contains(scope)&&!target.isContentEditable&&!target.closest('input,textarea,select'))
    event.preventDefault();
},true);
