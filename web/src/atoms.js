// Upgrade the initial textarea before adoption reads the draft. An input
// method already editing the native control keeps it for that mount.
for(const field of r.querySelectorAll('textarea[data-exact-atoms]')){
  if(field.composing)continue;
  const n=styledEditor();
  if(!n._styled)continue;
  for(const a of field.attributes)n.setAttribute(a.name,a.value);
  n.defaultValue=field.defaultValue;
  n.value=field.value;
  const active=field===document.activeElement;
  n.setSelectionRange(field.selectionStart,field.selectionEnd,field.selectionDirection);
  if(r._log)field._editorNode=n;
  if(r._draftEdits)(r._draftEdits.upgrades??=[]).push([field,n]);
  field.replaceWith(n);
  if(active)n.focus({preventScroll:true});
}
// Replay each edit at its original position among presses.
for(const entry of r._log??[])if(entry[0]?._editorNode)entry[0]=entry[0]._editorNode;

function syncAtoms(n,{atoms,atomFaces,plain}){
  if(!n._styled){
    n._atoms={plain};
    return;
  }
  n._styled.sync();
  const prior=n._atoms;
  if(prior&&prior.kinds===atoms&&prior.plain===plain&&cacheEqual(prior.rows,atomFaces))return;
  const faces=new Map((atomFaces??[]).map(([source,...face])=>[source,face]));
  n._atoms={rows:atomFaces,plain,kinds:atoms,roles:JSON.parse(atoms),faces,
    keys:JSON.stringify([...faces.keys()].map(source=>({source})))};
  if(!prior){
    n.addEventListener('click',e=>{
      const token=e.target._token;
      if(!token||n.disabled)return;
      n.focus();
      n.setSelectionRange(token[0],token[1]);
    });
  }
  n._styled.refresh();
}

// Merge the parser's sorted, nonoverlapping tokens with the editor's runs.
// A link's hidden markers and its visible label become one source interval.
function tokenRuns(n){
  const {kinds,roles,keys,faces}=n._atoms,source=n.value;
  const runs=editorRuns(n);
  n._atoms.tokens=null;
  if(!liveReader||!source)return runs;
  const tokens=n._atoms.tokens=editorFacts(n,kinds,keys,true);
  if(!tokens?.length)return runs;
  const result=[];
  let i=0,from=0;
  function through(to){
    while(i<runs.length&&runs[i][0]<to){
      const run=runs[i],[a,b,,style]=run,start=Math.max(a,from),end=Math.min(b,to);
      if(start===a&&end===b)result.push(run);
      else if(start<end)result.push([start,end,source.slice(start,end),style]);
      if(b>to)break;
      i++;
    }
  }
  for(const [a,b,index,label] of tokens){
    through(a);
    const face=faces.get(source.slice(a,b))??[];
    // A link label can span several runs. Only their shared styles apply
    // to the whole pill.
    let style;
    while(i<runs.length&&runs[i][0]<b){
      const [,end,,css]=runs[i];
      if(end>a){
        if(style===undefined)style=css;
        else if(style&&css!==style){
          const rules=css.split(';');
          style=style.split(';').filter(rule=>rules.includes(rule)).join(';');
        }
      }
      if(end>b)break;
      i++;
    }
    result.push([a,b,face[0]||label,style??'',null,roles[index],face]);
    from=b;
  }
  through(source.length);
  return result;
}
function drawAtom(span,run){
  const [a,b,,,,kind,[,,title,color,background,dir,aria]]=run;
  span._token=[a,b];
  span.contentEditable='false';
  span.setAttribute('data-exact-atom',kind.name);
  span.setAttribute('role',kind.role??'button');
  if(aria&&kind.role!=='none')span.setAttribute('aria-label',aria);
  if(title)span.title=title;
  if(dir)span.dir=dir;
  span.style.color=color;
  span.style.backgroundColor=background;
}
function tokenSelection(n,token){
  const atom=token?n.value.slice(token[0],token[1]):'';
  if(n._atoms.plain)return {formats:'',mixed:false,link:'',atom,unavailable:
    'bold italic code strike link heading bullet ordered task quote codeblock footnote figure indent outdent toggleTask'};
  const [selectionStart,selectionEnd,,,link]=token;
  const facts=editorFacts({value:n.value,selectionStart,selectionEnd});
  if(facts)return {formats:facts.formats,mixed:!link&&facts.mixed,atom,link,unavailable:'link'};
}
