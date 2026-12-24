// This worker owns one document's public client. Only the authorization URL,
// public account record and API replies can cross back to the page.
let config, login = 'none', subject = '', tokens, expires, timer, authorizing;
const base64 = bytes => btoa(String.fromCharCode(...bytes))
  .replaceAll('+', '-').replaceAll('/', '_').replaceAll('=', '');
const random = () => base64(crypto.getRandomValues(new Uint8Array(32)));
const redirect = self.location.origin + '/exact-oauth.html';
function clear() {
  clearTimeout(timer);
  tokens = expires = undefined;
  login = 'none';
  subject = '';
}
function watchExpiry() {
  clearTimeout(timer);
  if (!Number.isFinite(expires)) return;
  const remaining = expires - Date.now();
  if (remaining > 0) {
    // A long lifetime can exceed the browser's signed 32-bit timer delay.
    timer = setTimeout(watchExpiry, Math.min(remaining, 0x7fffffff));
    return;
  }
  self.postMessage({expired: login});
  clear();
}
// Only fixed messages may leave the worker. Provider errors can contain credentials.
class SignInProblem extends Error {}
function requireValue(ok) {
  if (!ok) throw Error('Sign-in failed');
}
function checkIdentity(record, sub) {
  for (const name of ['subject', 'sub']) {
    if (name in record) requireValue(record[name] === sub);
  }
  for (const name of ['issuer', 'iss']) {
    if (name in record) requireValue(record[name] === config.issuer);
  }
}
async function read(url, signal, options) {
  const response = await fetch(url, {...options, signal, credentials: 'omit',
    cache: 'no-store', redirect: 'error', referrerPolicy: 'no-referrer'});
  requireValue(response.status === 200 && response.body);
  const reader = response.body.getReader();
  const bytes = new Uint8Array(32768);
  let offset = 0;
  try {
    for (;;) {
      const {value, done} = await reader.read();
      if (done) break;
      bytes.set(value, offset);
      offset += value.length;
    }
  } finally {
    await reader.cancel();
  }
  return JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(bytes.subarray(0, offset)));
}
async function authorize(port, controller, api) {
  const signal = controller.signal;
  const state = random(), verifier = random();
  const challenge = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(verifier));
  const url = new URL(config.authorization);
  if (api.resource) url.searchParams.set('resource', api.resource);
  const client = {client_id: api.clientId, redirect_uri: redirect};
  for (const [key, value] of Object.entries({...client, state, scope: config.scope,
      response_type: 'code', code_challenge_method: 'S256', code_challenge: base64(new Uint8Array(challenge))})) {
    url.searchParams.set(key, value);
  }
  signal.throwIfAborted();
  const callback = await new Promise((resolve, reject) => {
    signal.addEventListener('abort', () => reject(signal.reason), {once: true});
    port.onmessage = event => event.data.cancel ? controller.abort() : resolve(new URL(event.data.href));
    port.postMessage({authorize: url.href});
  });
  const query = callback.searchParams;
  requireValue(callback.origin + callback.pathname === redirect && !callback.hash
    && !callback.username && !callback.password && !query.has('error')
    && query.getAll('state').length === 1 && query.get('state') === state
    && query.getAll('code').length === 1 && query.get('code')
    && (!query.has('iss') || (query.getAll('iss').length === 1 && query.get('iss') === config.issuer)));
  port.onmessage = () => controller.abort();
  const body = new URLSearchParams({...client, grant_type: 'authorization_code',
    code: query.get('code'), code_verifier: verifier});
  if (url.searchParams.has('resource')) body.set('resource', url.searchParams.get('resource'));
  const start = Date.now();
  const reply = await read(config.token, signal, {method: 'POST', body});
  requireValue(typeof reply.access_token === 'string' && /^[a-zA-Z0-9._~+/-]+=*$/.test(reply.access_token)
    && reply.token_type?.toLowerCase() === 'bearer');
  const deadline = reply.expires_in === undefined ? Infinity : start + 1000 * reply.expires_in;
  let info;
  try {
    info = await read(config.userInfo, signal, {headers: {Authorization: 'Bearer ' + reply.access_token}});
  } catch {
    throw new SignInProblem("Check that UserInfo accepts the API's access token and allows requests from this origin.");
  }
  if (typeof info?.sub !== 'string' || !info.sub.trim()) {
    throw new SignInProblem('UserInfo must return a nonempty sub.');
  }
  requireValue(deadline > Date.now());
  for (const secret of [reply.access_token, reply.refresh_token, reply.id_token]) {
    requireValue(!secret || !info.sub.includes(secret));
  }
  checkIdentity(reply, info.sub);
  checkIdentity(info, info.sub);
  signal.throwIfAborted();
  return {subject: info.sub, token: reply.access_token, deadline};
}
async function signIn(port, controller) {
  requireValue(!authorizing);
  authorizing = controller;
  const pending = new Map();
  let owner, deadline = Infinity;
  for (const api of [config, ...config.additionalClients]) {
    const origin = new URL(api.origin).origin;
    requireValue(!pending.has(origin));
    const result = await authorize(port, controller, api);
    owner ??= result.subject;
    if (result.subject !== owner) {
      throw new SignInProblem('Sign in to the same account for every client. UserInfo must return the same sub for each one.');
    }
    pending.set(origin, result.token);
    deadline = Math.min(deadline, result.deadline);
  }
  controller.signal.throwIfAborted();
  requireValue(deadline > Date.now());
  login = random();
  tokens = pending;
  expires = deadline;
  subject = owner;
  watchExpiry();
}
async function dispatch(data, port, controller) {
  if (tokens && Date.now() >= expires) watchExpiry();
  if (data.check) {
    port.postMessage({login, record: {state: tokens ? 'signed-in' : 'signed-out', subject, error: ''}});
    return;
  }
  if (data.login !== login) return port.postMessage({changed: true});
  if (data.change) {
    let ok = true, message = '';
    if (data.change === 'exactSignOut') {
      authorizing?.abort();
      clear();
    } else {
      try {
        await signIn(port, controller);
      } catch (error) {
        ok = false;
        message = error instanceof SignInProblem ? error.message : 'Sign-in failed or was cancelled';
      } finally {
        if (authorizing === controller) authorizing = undefined;
      }
    }
    port.postMessage({login: data.login, record: {ok, code: ok ? '' : 'SignInFailed',
      message, retryable: !ok}});
    return;
  }
  const target = new URL(data.url);
  requireValue(!target.username && !target.password && [config, ...config.additionalClients]
    .some(api => new URL(api.origin).origin === target.origin));
  const token = tokens?.get(target.origin);
  const headers = new Headers(data.headers);
  headers.delete('Exact-Login');
  if (token) headers.set('Authorization', 'Bearer ' + token);
  const response = await fetch(target, {headers, body: data.body, method: data.method,
    signal: controller.signal, redirect: 'error', cache: 'no-store', credentials: 'omit',
    referrerPolicy: 'no-referrer'});
  if (token && data.login === login && Date.now() >= expires) watchExpiry();
  if (token && response.status === 401 && data.login === login) clear();
  if (data.login !== login) return port.postMessage({changed: true});
  const stream = response.body;
  port.postMessage({login, status: response.status, stream}, stream ? [stream] : []);
}
self.onmessage = ({data, ports: [port]}) => {
  if (!config) {
    config = {...data, origin: new URL(data.origin).origin};
    return;
  }
  const controller = new AbortController();
  port.onmessage = () => controller.abort();
  dispatch(data, port, controller).catch(() => port.postMessage({failed: true}));
};
