function routeLink(s){
  let href=s,away=0,refused;
  try{href=routeHref(s);}catch(error){if(!error.reason)throw error;refused=error;}
  try{
    const url=new URL(s,location.href);
    if(refused)routeHref(s.replace(/[?#].*/,'?'));
    else if(/^ *https?:/i.test(s)&&url.origin===location.origin)routeURL(url.pathname);
  }catch({reason}){away=+(reason==='UnknownRoute');}
  if(refused&&!away)throw refused;
  return {href,'data-exact-away':away};
}
