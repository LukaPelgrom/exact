// Unbound editors have no input action to track composition for them.
for(const type of ['compositionstart','compositionend','input','focusout']){
  r.addEventListener(type,e=>{
    const n=e.target;
    if(!n.hasAttribute('data-exact-editor'))return;
    if(type==='input'&&!e.isTrusted||type==='focusout'&&document.hidden)return;
    n._blockComposing=type==='compositionstart'||e.isComposing===true;
  },true);
}
// The turn can replace the field, its draft or its selection before commands run.
function queueBlockMove(id,key,down){
  const field=document.activeElement;
  const writable=n=>n?.hasAttribute('data-exact-editor')&&/*atoms{*/!n._atoms?.plain&&/*}else{*//*}atoms*/!n.readOnly&&!n.disabled&&!n.composing&&!n._eventComposing&&!n._blockComposing;
  if(!liveReader||!writable(field))return;
  const {value,selectionStart:start,selectionEnd:end}=field;
  browserCommands.push([()=>focusById(id,key,node=>{
    if(node!==field||document.activeElement!==node||!writable(node)||node.value!==value||
       node.selectionStart!==start||node.selectionEnd!==end)return;
    const source=new TextEncoder().encode(value),at=liveReader.prepare(source.length);
    if(!at)return;
    new Uint8Array(liveReader.memory.buffer,at,source.length).set(source);
    const result=liveReader.move_block(start,end,down);
    if(!result)return;
    // Four UTF-16 offsets precede the single UTF-8 replacement.
    const bytes=new DataView(liveReader.memory.buffer,result,liveReader.size());
    const first=bytes.getUint32(0,true),last=bytes.getUint32(4,true);
    const selection=[bytes.getUint32(8,true),bytes.getUint32(12,true)];
    const text=new TextDecoder('utf-8',{ignoreBOM:true}).decode(new Uint8Array(bytes.buffer,result+16,bytes.byteLength-16));
    replaceEditor(node,value.slice(0,first)+text+value.slice(last),selection,first,last);
  })]);
}
