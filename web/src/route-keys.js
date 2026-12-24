// Without a focused control the browser delivers keys to body, outside the route host.
function routeKey(e){
  if(e.target!==r||e.key==null||e.defaultPrevented||r.querySelector('dialog:modal'))return;
  const hosts=[...r.querySelectorAll('[data-route-navigate]')].filter(n=>
    n._navigateRun&&!n.closest('[inert]')&&n.getClientRects().length&&getComputedStyle(n).visibility==='visible');
  if(hosts.length!==1)return;
  const n=hosts[0];
  n._events?.[e.type+':Capture']?.(e);
  if(!e.cancelBubble&&n.isConnected)n._events?.[e.type+':Listener']?.(e);
}
if(r===document.body)for(const type of ['keydown','keyup'])r.addEventListener(type,routeKey);
