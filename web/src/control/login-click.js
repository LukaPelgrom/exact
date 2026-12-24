e=>{
  const button=e.target;
  if(!button.matches?.('form>button[hidden][type=submit]'))return;
  e.stopImmediatePropagation();
  const field=button.getRootNode().activeElement;
  if(field===button.previousElementSibling)return;
  e.preventDefault();
  if(field?.form===button.form)field.parentElement.requestSubmit?.();
}
