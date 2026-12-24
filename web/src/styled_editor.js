// The reader supplies the styles. Preserve source whitespace between runs,
// with only the source engine's hidden and replaced ranges elided.
function editorRuns(field){
  const source=field.value,plain=()=>[[0,source.length,source,'']];
  field._pairs=[];
  if(!source)return [];
  if(!liveReader/*atoms{*/?.parse||field._atoms?.plain/*}else{*//*}atoms*/)return plain();
  const rows=liveMarkdown(source,'editor',2);
  if(!rows)return plain();
  const [syntax,pairs]=editorFacts({value:source},'projection');
  const pieces=[
    ...syntax.h.map(([a,b])=>[a,b,'','']),
    ...syntax.r.map(([a,b,k,t])=>[a,b,['•','☐','☑','────────',t][k],'']),
    ...rows.filter(row=>row.range.length).map(({range:[a,b],attrs})=>
      [a,b,source.slice(a,b),attrs.style+(attrs.href?'text-decoration:underline;':'')])
  ].sort((a,b)=>a[0]-b[0]);
  const runs=[];
  let last=0;
  for(const p of pieces){
    const [a,b]=p;
    if(a<last||b<a||b>source.length)return plain();
    if(a>last)runs.push([last,a,source.slice(last,a),'']);
    if(p[2])runs.push(p);
    last=b;
  }
  if(last<source.length)runs.push([last,source.length,source.slice(last),'']);
  if(!runs.length)return plain();
  field._pairs=pairs;return runs;
}

// One source value and a pair of UTF-16 offsets outlive each DOM projection.
function styledEditor(){
  const n=document.createElement('div');
  n.setAttribute('contenteditable','plaintext-only');
  if(n.contentEditable!=='plaintext-only'||!globalThis.WebAssembly)return document.createElement('textarea');
  n.setAttribute('role','textbox');n.setAttribute('aria-multiline','true');
  let value='',runs=[],start=0,end=0,back=false,last,focused,identity,composing,before,typing,queued=false;
  const undo=[],redo=[];
  function forget(){undo.length=redo.length=0;before=typing=null}
  function closed(){return !n.isConnected||n._retired||n.readOnly||n.disabled}
  function range(a,b){
    const r=document.createRange();
    function point(offset){
      for(const [i,j,text,,node] of runs){
/*atoms{*/        if(node._token&&offset<=j)return [n,Array.prototype.indexOf.call(n.childNodes,node)+(offset>i?1:0)];
/*}else{*//*}atoms*/        if(offset<=j)return [node.firstChild,offset<=i?0:offset===j?text.length:Math.min(offset-i,text.length)];
      }
      const text=runs.at(-1)?.[4].firstChild;
      return text?[text,text.length]:[n,0];
    }
    r.setStart(...point(a));r.setEnd(...point(b));return r;
  }
  function snapshot(){return [value,start,end,back]}
  function restore(){
    if(document.activeElement!==n||composing)return;
    const r=range(start,end),s=document.getSelection();
    if(!s)return;
    const a=[r.startContainer,r.startOffset],b=[r.endContainer,r.endOffset];
    s.setBaseAndExtent(...(back?b:a),...(back?a:b));
    last=[s.anchorNode,s.anchorOffset,s.focusNode,s.focusOffset];
  }
  function notify(){
    if(queued)return;
    queued=true;
    // A microtask between native input listeners would report the old model.
    setTimeout(()=>{
      queued=false;
      if(document.activeElement===n&&!composing)n.dispatchEvent(new Event('selectionchange'));
    });
  }
  function sourceAt(pos,right){
    for(const [i,j,text/*atoms{*/,,,kind/*}else{*//*}atoms*/] of runs){/*atoms{*/
      if(kind&&pos>0&&pos<text.length)return right?i:j;/*}else{*//*}atoms*/
      if(pos<text.length||pos===text.length&&!right){
        if(pos===0)return i;
        if(text.length!==j-i)return j;
        return i+pos;
      }
      pos-=text.length;
    }
    return value.length;
  }
  function read(){
    if(document.activeElement!==n||composing)return;
    const s=document.getSelection(),points=s&&[s.anchorNode,s.anchorOffset,s.focusNode,s.focusOffset];
    if(!s?.rangeCount||!n.contains(s.anchorNode)||!n.contains(s.focusNode)||last?.every((v,i)=>v===points[i]))return;
    last=points;
    const r=s.getRangeAt(0);
    function offset(node,k,right){
      if(node===n&&(k===0||k===n.childNodes.length))return k?value.length:0;
      const prefix=document.createRange();prefix.setStart(n,0);prefix.setEnd(node,k);
      return sourceAt(prefix.toString().length,node.nodeType===3?k===0:right);
    }
    start=offset(r.startContainer,r.startOffset,true);
    end=r.collapsed?start:offset(r.endContainer,r.endOffset,false);
    back=!r.collapsed&&(s.anchorNode!==r.startContainer||s.anchorOffset!==r.startOffset);
    notify();
  }
/*atoms{*/  function normalizeTokens(){
    for(const [i,j,,,,kind] of runs){
      if(!kind)continue;
      if(i<start&&start<j)start=start===end?j:i;
      if(i<end&&end<j)end=j;
    }
  }
/*}else{*//*}atoms*/  function draw(){
    runs=/*atoms{*/n._atoms?tokenRuns(n):/*}else{*//*}atoms*/editorRuns(n);/*atoms{*/
    if(n._atoms)normalizeTokens();/*}else{*//*}atoms*/
    const nodes=runs.map(run=>{
      const span=document.createElement('span');
      span.style.cssText=run[3];
      span.append(document.createTextNode(run[2]));
/*atoms{*/      if(run[5])drawAtom(span,run);
/*}else{*//*}atoms*/      return run[4]=span;
    });
    if(value.endsWith('\n'))nodes.push(document.createElement('br'));
    n.replaceChildren(...nodes);
    restore();notify();
  }
  function input(type,data=null){
    n.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:type,data}));
  }
  // A saved draft may already exceed the limit. Let each edit shorten it.
  function overLimit(text){
    const max=n.maxLength;
    return max>=0&&text.length>max&&text.length>=value.length;
  }
  function write(text,a,b,type,data,prior=snapshot()){
    if(closed()||overLimit(text))return false;
    const now=performance.now(),simple=type==='insertText'&&data?.length===1&&prior[1]===prior[2];
    if(!simple||!typing||typing.pos!==prior[1]||now-typing.at>1000){
      undo.push(prior);
      let size=undo.reduce((sum,[s])=>sum+s.length,0);
      while(undo.length>1&&(undo.length>100||size>524288))size-=undo.shift()[0].length;
    }
    typing=simple?{pos:b,at:now}:null;
    redo.length=0;
    value=text;start=a;end=b;back=false;
    draw();return true;
  }
  // Expand deletions of complete labels to include their hidden syntax.
  // For partial labels crossing a boundary keep the surviving opener or closer.
  function replace(a,b,data){
    let close='',open='';
    for(const [i,j,k,l] of n._pairs??[]){
      if(a<=j&&b>=k&&(!data||a<j||b>k)){
        a=Math.min(a,i);b=Math.max(b,l);
      }else if(j<a&&a<=k&&l<=b)close+=value.slice(k,l);
      else if(a<=i&&j<=b&&b<k)open=value.slice(i,j)+open;
    }
    const caret=a+close.length+data.length;
    return [value.slice(0,a)+close+data+open+value.slice(b),caret,caret];
  }
  function splice(a,b,data,type,prior){
    return write(...replace(a,b,data),type,data,prior);
  }
  function insert(data,type){
    read();
    if(splice(start,end,data,type))input(type,data);
  }
  function history(reverse){
    if(closed()||composing)return;
    const state=(reverse?undo:redo).pop();
    if(!state)return;
    read();(reverse?redo:undo).push(snapshot());
    typing=null;[value,start,end,back]=state;
    draw();input(reverse?'historyUndo':'historyRedo');
  }
  n._styled={
    sync(){
      const on=!n.disabled&&!n.readOnly;
      const mode=on?'plaintext-only':'false';
      if(identity!==n.id||n.disabled)forget();
      identity=n.id;
      if(n.contentEditable!==mode)n.contentEditable=mode;
      n.ariaPlaceholder=n.getAttribute('placeholder');
      n.ariaReadOnly=String(n.readOnly);n.ariaDisabled=String(n.disabled);
    },
    refresh(){if(!composing){read();draw()}},
/*atoms{*/    rewrite(text,a,b){
      typing=before=null;
      value=text;start=a;end=b;
      if(a===b)back=false;
      draw();
    },
/*}else{*//*}atoms*/    replace(text,a,b){
      if(overLimit(text))return;
      n.focus({preventScroll:true});
      if(document.activeElement!==n)return;
      read();
      if(write(text,a,b,'insertReplacementText'))input('insertReplacementText');
    },
    read
  };
  Object.defineProperties(n,{
    value:{get:()=>composing?.pending?.[0]??value,set(text){
      if(text===value)return;
      value=String(text);forget();
      start=end=value.length;back=false;draw();
    }},
    defaultValue:{get:()=>n._default??'',set(text){n.value=n._default=text}},
    selectionStart:{get(){read();return composing?.pending?.[1]??start}},
    selectionEnd:{get(){read();return composing?.pending?.[2]??end}},
    selectionDirection:{get(){read();return back?'backward':'forward'}},
    maxLength:{get:()=>Number(n.getAttribute('maxlength')??-1)},
    readOnly:{get:()=>n.hasAttribute('readonly')},
    disabled:{get:()=>n.hasAttribute('disabled')}
  });
  n.createValueRange=range;
  n.setSelectionRange=(a,b,dir)=>{
    end=Math.max(0,Math.min(b,value.length));start=Math.max(0,Math.min(a,end));back=dir==='backward';
/*atoms{*/    if(n._atoms)normalizeTokens();
/*}else{*//*}atoms*/    restore();notify();
  };
  n.select=()=>{n.focus();n.setSelectionRange(0,value.length)};
  n.addEventListener('focus',()=>{focused=value;restore();notify()});
  n.addEventListener('blur',()=>{
    typing=null;
    if(!document.hidden)finishComposition(composing?.data);
    if(focused!==value)n.dispatchEvent(new Event('change',{bubbles:true}));
  });
  n.addEventListener('keydown',e=>{
    if(e.defaultPrevented||composing||e.isComposing||e.altKey||e.ctrlKey===e.metaKey)return;
    const k=e.key.toLowerCase();
    if(k==='a'){e.preventDefault();n.select()}
    if(k==='z'||k==='y'){e.preventDefault();history(k==='z'&&!e.shiftKey)}
  });
/*atoms{*/  for(const type of ['copy','cut'])n.addEventListener(type,e=>{
    if(!n._atoms||e.defaultPrevented||!e.clipboardData||composing)return;
    read();
    if(start===end)return;
    e.preventDefault();
    e.clipboardData.setData('text/plain',value.slice(start,end));
    if(type==='cut'&&splice(start,end,'','deleteByCut'))input('deleteByCut');
  });
/*}else{*//*}atoms*/  n.addEventListener('paste',e=>{
    if(e.defaultPrevented||composing||!e.clipboardData)return;
    e.preventDefault();insert(e.clipboardData.getData('text/plain').replace(/\r\n?/g,'\n'),'insertFromPaste');
  });
  n.addEventListener('beforeinput',e=>{
    if(e.defaultPrevented||composing||e.isComposing)return;
    read();before=snapshot();
    if(!e.cancelable)return;/*atoms{*/
    if(n._atoms){
      if(n._atoms.plain&&(e.inputType==='insertParagraph'||e.inputType==='insertLineBreak')){
        e.preventDefault();insert('\n',e.inputType);return;
      }
      const back=e.inputType==='deleteContentBackward';
      if(back||e.inputType==='deleteContentForward'){
        const token=runs.find(([a,b,,,,kind])=>kind&&(back?b===start:a===end));
        if(start!==end||token){
          e.preventDefault();
          const [a,b]=start===end?token:[start,end];
          if(splice(a,b,'',e.inputType))input(e.inputType);
          return;
        }
      }
    }/*}else{*//*}atoms*/
    if(e.inputType==='historyRedo'||e.inputType==='historyUndo'){
      e.preventDefault();history(e.inputType==='historyUndo');
    }else if(e.inputType==='insertText'&&e.data!=null){
      e.preventDefault();insert(e.data,e.inputType);
    }
  });
  n.addEventListener('compositionstart',()=>{read();composing=snapshot()});
  function finishComposition(data){
    if(!composing)return;
    const prior=composing;composing=null;
    if(!data||value!==prior[0]||!splice(prior[1],prior[2],data,'insertCompositionText',prior))draw();
  }
  n.addEventListener('compositionend',e=>finishComposition(e.data));
  // Native deletion, dictation and autocorrect may arrive without a
  // cancelable beforeinput. Map only the changed visible text to source.
  n.addEventListener('input',e=>{
    if(composing){
      if(e.isComposing){
        composing.data=e.data;
        composing.pending=replace(composing[1],composing[2],e.data??'');
        return;
      }
      // Missing compositionend. Hear the browser's final DOM edit once.
      before=composing;composing=null;
    }else if(!e.isTrusted)return;
    const visible=runs.map(p=>p[2]).join(''),next=n.textContent;
    const prior=before??snapshot();before=null;
    if(visible===next)return;
    let a=0,b=visible.length,c=next.length;
    const sel=document.getSelection();
    let limit=c;
    if(sel?.rangeCount&&n.contains(sel.focusNode)){
      const after=sel.getRangeAt(0).cloneRange();after.setStart(n,0);
      limit=after.toString().length;
    }
    while(a<b&&a<c&&a<limit&&visible[a]===next[a])a++;
    while(b>a&&c>a&&visible[b-1]===next[c-1]){b--;c--}
    const left=a===0&&b===visible.length?0:sourceAt(a,true);
    const right=a===0&&b===visible.length?value.length:b===a?left:sourceAt(b,false);
    if(!splice(left,right,next.slice(a,c),e.inputType,prior))draw();
  },true);
  return n;
}
document.addEventListener('selectionchange',()=>document.activeElement?._styled?.read());
