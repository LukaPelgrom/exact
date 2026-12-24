// Field selections live on the control. Reader selections live on the document.
function attachSelection(n,type,run){
  if(n._styled||n.matches('textarea,input')){
    const deliver=e=>{
      if(type==='select'&&n.hasAttribute('data-exact-editor')){
        const s=editorFacts(n);
        if(s)run({target:n,selection:[s.formats,s.mixed,s.link,s.unavailable,s.atom],stopPropagation(){}});
      }else run(e);
    };
    n.addEventListener(type,deliver);
    if(type==='select'&&n.hasAttribute('data-exact-editor')){
      for(const k of ['selectionchange','focus'])n.addEventListener(k,deliver);
    }
    return;
  }
  n.setAttribute('data-exact-selection','');
  n._readSelection=run;/*source{*/
  if(n.hasAttribute('data-markdown-source'))return;/*}else{*//*}source*/
  // Hand off the final range after a drag. Selection changes during it
  // would replace the reader with an editor before the user lets go.
  let press;
  n.addEventListener('pointerdown',e=>{
    press=null;
    if(n.dataset.markdownSourceSelection!=='true'||!e.isPrimary||e.button||e.target.closest('a[href]'))return;
    const touch=e.pointerType==='touch';
    press={touch,blocked:touch&&readerDrag(n),source:n._markdown,x:e.clientX,y:e.clientY};
  });
  for(const type of ['pointercancel','contextmenu'])n.addEventListener(type,()=>{if(press)press.blocked=true});
  n.addEventListener('click',e=>{
    const down=press;
    press=null;
    if(!down||n.dataset.markdownSourceSelection!=='true'||!e.detail||e.button||
       e.altKey||e.ctrlKey||e.metaKey||e.shiftKey||e.defaultPrevented||e.target.closest('a[href]'))return;
    let range=readerDrag(n);
    if(down.blocked||down.source!==n._markdown||(down.touch&&range))return e.stopPropagation();
    if(!range||Math.hypot(e.clientX-down.x,e.clientY-down.y)<=3){
      const pos=document.caretPositionFromPoint?.(e.clientX,e.clientY);
      if(pos){
        range=document.createRange();
        range.setStart(pos.offsetNode,pos.offset);range.collapse(true);
      }else range=document.caretRangeFromPoint?.(e.clientX,e.clientY);
      if(!range)return;
    }
    if(!range.collapsed)e.stopPropagation();
    if(!n.contains(range.startContainer)||!n.contains(range.endContainer))return;
    const selection=readerSelection(n,range,true);
    if(!selection)return;
    e.stopPropagation();
    run({target:n,selection,stopPropagation(){}});
  });
}
document.addEventListener('selectionchange',e=>{
  if(e.target!==document)return;
  const sel=document.getSelection();
  const range=sel?.rangeCount?sel.getRangeAt(0):null;
  for(const node of r.querySelectorAll('[data-exact-selection]')){
    if(node.dataset.markdownSourceSelection==='true')continue;
    let value=['',0,0,[]];
    if(range?.intersectsNode(node)){
      const local=range.cloneRange();
      if(!node.contains(local.startContainer))local.setStart(node,0);
      if(!node.contains(local.endContainer))local.setEnd(node,node.childNodes.length);
      value=/*source{*/node.hasAttribute('data-markdown-source')?
        sourceSelection(node,local)??value:/*}else{*//*}source*/readerSelection(node,local,false);
    }else if(!node._selected)continue;/*source{*/
    if(node.hasAttribute('data-markdown-source')){
      if(!node._selected&&value[1]===value[2])continue;
      watchSource(node,value[1]!==value[2]?range:null);
    }/*}else{*//*}source*/
    node._selected=value[1]!==value[2];
    node._readSelection({target:node,selection:value,stopPropagation(){}});
  }
});

function readerDrag(node){
  const sel=document.getSelection();
  if(!sel?.rangeCount||sel.isCollapsed)return;
  const range=sel.getRangeAt(0);
  if(range.intersectsNode(node))return range;
}
function readerSelection(node,local,source){
  const prefix=document.createRange();
  prefix.setStart(node,0);
  function offset(container,pos,end){
    prefix.setEnd(container,pos);
    let i=prefix.toString().length;
    if(node._ranges){
      let last=0;
      for(const [length,a,b] of node._ranges){
        if(i<length||(i===length&&end)){
          if(source&&(a==null||b-a!==length))return;
          return a==null?last:Math.min(a+i,b);
        }
        i-=length;
        if(b!=null)last=b;
      }
      return last;
    }
    return i;
  }
  const atEnd=source&&local.startContainer.nodeType===3&&local.startOffset===local.startContainer.length;
  const start=offset(local.startContainer,local.startOffset,atEnd);
  const end=local.collapsed?start:offset(local.endContainer,local.endOffset,true);
  if(start===undefined||end===undefined)return;
  const rects=local.collapsed?[]:Array.from(local.getClientRects(),b=>[b.x,b.y,b.width,b.height,false,false]);
  return [local.toString(),start,end,rects];
}
