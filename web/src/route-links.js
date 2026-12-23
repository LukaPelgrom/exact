function routeInput(raw,owner){/*action*/turn(()=>{nav=routeMove('go',nav,raw)});}
/*listener*/
  if(/*startup*/publishing||!r.isConnected||!event.canIntercept||event.hashChange||event.downloadRequest!==null||!['push','replace'].includes(event.navigationType))return;
  const a=event.sourceElement?.closest('a');
  if(a?.matches('/*native-link*/'))return;/*external*/
/*fragment*/
  /*owner*/
  const url=new URL(event.destination.url);if(url.origin!==location.origin)return;
  let destination=url.pathname+url.search/*raw-hash*/;
  try{destination=routeURL(destination).url/*stack-hash*/;}catch{event.preventDefault();routeInput(destination,owner);return;}
