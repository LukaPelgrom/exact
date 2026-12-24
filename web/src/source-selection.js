// A replacement can leave both DOM endpoints untouched. Never apply the old
// selection to the replacement, even when only a hidden destination changed.
function clearSource(node,range){
  if(node._sourceRange!==range)return;
  const mounted=node.isConnected&&r.contains(node);
  const current=mounted&&readerDrag(node);
  if(current&&current!==range)return;
  if(current)document.getSelection().removeAllRanges();
  watchSource(node,null);
  node._selected=false;
  if(mounted)node._readSelection({target:node,selection:['',0,0,[]],stopPropagation(){}});
}

function watchSource(node,range){
  node._sourceObserver?.disconnect();
  node._sourceRange=range;
  if(!range){
    node._sourceObserver=null;
    return;
  }
  const observer=node._sourceObserver=new MutationObserver(changes=>{
    if(!node.isConnected||!r.contains(node)||changes.some(change=>node.contains(change.target)))
      clearSource(node,range);
  });
  // Watch the path for removal, and the paragraphs for text and reader
  // changes. A card's visible label can change independently of its source.
  for(let parent=node.parentElement;parent;parent=parent.parentElement)
    observer.observe(parent,{childList:true});
  const attributeFilter=['data-markdown-source','data-exact-source-ranges'];
  observer.observe(node,{attributeFilter,childList:true});
  for(const part of node.children)observer.observe(part,part.hasAttribute('data-markdown-source')?
    {attributeFilter}:{attributeFilter,childList:true,characterData:true,subtree:true});
}

// Each continuation keeps the end of its source line. The reader may
// strip indentation and prepend quote bars. Only live readers keep LF
// in their text nodes. CR counts toward the source offset in both.
function sourceLines(text,runs,visible){
  const ranges=[];
  let pos=0;
  for(const [size,a,b] of runs){
    const fixed=Array.isArray(size);
    if(a==null){
      const length=fixed?size.reduce((n,w)=>n+w,0):size;
      if(length)ranges.push([length]);
      pos+=length;
      continue;
    }
    const widths=fixed?size:visible.slice(pos,pos+size).split('\n').map(s=>s.length);
    const lines=text.slice(a,b).split('\n');
    if(lines.length!==widths.length)return;
    let at=a;
    for(const [i,width] of widths.entries()){
      const raw=lines[i];
      const line=visible.slice(pos,pos+width);
      const body=i&&line!==raw?raw.trimStart():raw;
      if(!line.endsWith(body))return;
      if(width>body.length)ranges.push([width-body.length]);
      const end=at+raw.length;
      const lf=!fixed&&i+1<widths.length?1:0;
      if(body.length+lf)ranges.push([body.length+lf,end-body.length,end+lf]);
      pos+=width+lf;
      at=end+1;
    }
  }
  if(pos===visible.length)return ranges;
}

function sourceSelection(node,range){
  if(range.collapsed)return;
  const source=node.dataset.markdownSource;
  let start,end,next=0;
  // Match each piece at its exact position. Only line breaks may be
  // outside the pieces, so repeated labels never decide an offset.
  for(const part of node.children){
    const block=part.dataset.markdownSource;
    const fixed=block===undefined&&part.firstElementChild?.dataset.exactSourceRanges;
    const [text,ranges]=fixed?JSON.parse(fixed):[block??part._markdown??part.textContent,part._ranges];
    const at=source.indexOf(text,next);
    if(at<0||!/^[\r\n]*$/.test(source.slice(next,at)))return;
    const limit=at+text.length;
    next=limit;
    if(!range.intersectsNode(part))continue;
    const begins=part.contains(range.startContainer),ends=part.contains(range.endContainer);
    let lo=at,hi=limit;
    if(begins||ends){
      const local=range.cloneRange();
      if(!begins)local.setStart(part,0);
      if(!ends)local.setEnd(part,part.childNodes.length);
      // A range can touch the last caret of one child or the first of the next.
      if(!local.toString())continue;
      if(block===undefined){
        if(!ranges&&part.textContent!==text)return;
        if(fixed){
          part._ranges=sourceLines(text,ranges,part.textContent);
          if(!part._ranges)return;
        }
        // Map only real endpoints. The other edge may be a synthetic marker.
        if(!begins||!ends)local.collapse(begins);
        const selection=readerSelection(part,local,true);
        if(!selection)return;
        if(begins)lo+=selection[1];
        if(ends)hi=at+selection[2];
      }
    }
    start??=lo;
    end=hi;
  }
  if(!/^[\r\n]*$/.test(source.slice(next))||!(start<end))return;
  const rects=Array.from(range.getClientRects(),b=>[b.x,b.y,b.width,b.height,false,false]);
  return [source.slice(start,end),start,end,rects];
}
