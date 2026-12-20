function $symbolSource(value){
  return Object.hasOwn($symbols,value)?$symbols[value]:$image(value);
}
function $symbolRow(row,tinted){
  const {src,alt,...attrs}=row.attrs;
  if(!Array.isArray(src)){
    if(tinted)throw Error('tint-color needs a portable symbol');
    row.attrs={loading:attrs.fetchpriority==='high'?'eager':'lazy',decoding:'async',...row.attrs};
    return row;
  }
  row.tag='svg';
  row.ns='http://www.w3.org/2000/svg';/*methods*/
  // The keyed writer must replace an HTML image if its namespace changes.
  row.key='svg:'+row.key;
  if(alt!=null){
    attrs['aria-label']=alt;
    if(!attrs.role&&attrs['aria-hidden']==null)attrs['aria-hidden']=alt==='';
  }
  row.attrs={viewBox:src[0],width:'1em',height:'1em',role:'img',/*mask*/...attrs,'data-symbol':src[1]};
  return row;
}
