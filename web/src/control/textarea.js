function writeTextarea(n,value){
  const old=n.value;
  if(old===value)return;
  if(n!==n.ownerDocument?.activeElement||/*atoms{*/!n._styled&&(/*}else{*//*}atoms*/!old/*control.unsupported*//*atoms{*/)/*}else{*//*}atoms*/){n.value=value;return;}
  if(value/*control.single*/)value=value.replace(/[\r\n]/g,'');
  let i=0,end=old.length,to=value.length;
  while(i<end&&old[i]===value[i])i++;
  while(end>i&&to>i&&old[end-1]===value[to-1]){
    end--;
    to--;
  }
  const {selectionStart,selectionEnd,selectionDirection}=n;
  const carry=p=>p<=i?p:to+Math.max(0,p-end);
/*atoms{*/  if(n._styled)return n._styled.rewrite(value,carry(selectionStart),carry(selectionEnd));
/*}else{*//*}atoms*/  n.setRangeText(to>i?value.slice(i,to):'',i,end);
  n.setSelectionRange(carry(selectionStart),carry(selectionEnd),selectionDirection);
}
