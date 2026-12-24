// An account is local to this tab. The worker never returns credentials.
const clientWorker = new Worker('/exact-oauth-worker.js');
const publicClient = /*public.client*/{};
const publicOrigins = new Set([publicClient, ...publicClient.additionalClients].map(c => new URL(c.origin).origin));
clientWorker.postMessage(publicClient);
const clientFailed = new AbortController();
clientWorker.onerror = () => clientFailed.abort();
clientWorker.onmessage = ({data}) => {
  if (data.expired === accountLogin) accountFenceTurn();
  // Expiry can overtake a pending session read on its separate message port.
  if (accountLogin === null) accountAsk();
};
function publicSend(request, options) {
  return new Promise((resolve, reject) => {
    const popup = request.change === 'exactSignIn' ? window.open('about:blank', '_blank', 'popup') : null;
    if (popup) popup.opener = null;
    const {port1, port2} = new MessageChannel();
    const signal = AbortSignal.any([options.signal, clientFailed.signal]);
    let timer;
    function finish() {
      signal.removeEventListener('abort', cancel);
      clearInterval(timer);
      port1.close();
      popup?.close();
    }
    function cancel() {
      port1.postMessage({cancel: true});
      finish();
      reject(Error('Account request cancelled'));
    }
    if (signal.aborted) return cancel();
    signal.addEventListener('abort', cancel, {once: true});
    port1.onmessage = ({data}) => {
      if (data.authorize) {
        if (!popup || popup.closed) return cancel();
        popup.location.replace(data.authorize);
        const start = Date.now();
        timer = setInterval(() => {
          if (popup.closed || Date.now() - start > 300000) return cancel();
          // Cross-origin while the provider is showing its sign-in page.
          let callback;
          try { callback = new URL(popup.location.href); } catch { return; }
          if (callback.origin + callback.pathname !== location.origin + '/exact-oauth.html') return;
          clearInterval(timer);
          popup.location.replace("about:blank");
          port1.postMessage({href: callback.href});
        }, 100);
        return;
      }
      finish();
      if (data.failed) return reject(Error('Account request failed'));
      const headers = {'Cache-Control': 'no-store', [loginHeader]: data.login || 'changed'};
      resolve(data.record ? Response.json(data.record, {headers})
        : new Response(data.stream, {headers, status: data.changed ? 409 : data.status}));
    };
    const {method, headers, body} = options;
    clientWorker.postMessage({method, headers, body, url: new URL(request.url, location.href).href,
      check: request.check, login: request.login, change: request.change}, [port2]);
  });
}
