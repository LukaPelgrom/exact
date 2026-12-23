// The answers of a page's opening requests, sent with the page (LLP 1153.005).
import { createHash } from 'node:crypto';

const OPENING = '<script data-exact-route-requests>', CLOSE = '</script>';
export const LIMITS = { pages: 64, requests: 8, bytes: 1024 * 1024, wait: 250 };
// Names this server in its requests, so that a page whose data is another page does not ask forever.
const VIA = '1.1 exact-page-data';

/**
 * The requests a page's opening script makes at an address. The script runs here with a `fetch`
 * that records, and no page: where it holds the session too, it stops at its first need of one.
 */
export function openingRequests(script, address) {
  const requests = [], pending = new Promise(() => {}), ignore = () => {};
  const page = {
    globalThis: { origin: address.origin, navigation: { currentEntry: { key: '', getState: ignore } } },
    location: address,
    document: { currentScript: {}, body: {} },
    fetch: (url, options = {}) => (requests.push({ url, options }), pending),
    addEventListener: ignore,
    removeEventListener: ignore,
  };
  try {
    new Function(...Object.keys(page), script)(...Object.values(page));
  } catch {}
  return requests;
}

/** One reply as the browser would read it, or null where the browser must ask for itself. */
async function answer({ url, options }, { origin, href }, signal) {
  const target = new URL(url, origin), foreign = target.origin !== origin, headers = new Headers(options.headers);
  if (origin.startsWith('https:') && target.protocol !== 'https:') return null;
  // Any other header has the browser ask the upstream's permission first (Fetch, CORS-safelisted request-header).
  if (foreign && [...headers].some(([name, value]) => name !== 'accept' || value.length > 128 || /[^\t -~]|["():<>?@[\\\]{}]/.test(value))) return null;
  headers.set('via', VIA);
  headers.set('referer', foreign ? origin + '/' : href);
  if (foreign) headers.set('origin', origin);
  const reply = await fetch(target, { headers, redirect: 'error', signal });
  const allowed = reply.headers.get('access-control-allow-origin');
  const varies = (reply.headers.get('vary') ?? '').toLowerCase().split(',').map(name => name.trim());
  if (reply.status !== 200 || !/^application\/([\w.+-]+\+)?json\s*(;|$)/i.test(reply.headers.get('content-type') ?? '')
      || foreign && allowed !== '*' && allowed !== origin
      || varies.some(name => name && name !== 'origin' && name !== 'accept-encoding')) {
    await reply.body?.cancel();
    return null;
  }
  const parts = [];
  let size = 0;
  for await (const part of reply.body ?? []) {
    if ((size += part.length) > LIMITS.bytes) return null;
    parts.push(part);
  }
  const text = new TextDecoder().decode(Buffer.concat(parts));
  return /[\0-\x02]/.test(text) ? null : { url, text, cache: reply.headers.get('cache-control') ?? '' };
}

/**
 * An answer as a comment after the body. A redraw clears the elements it did not make from the
 * body, at any point of the document's arrival; it leaves this alone. No JSON text holds U+0001,
 * which stands for the `>` that could close the comment, or U+0002, which tells a whole answer from
 * one that the end of a cut document closed.
 */
const comment = ({ text, cache }, i) => `<!--${`exact-answer ${i} ${cache}\n${text}\x02`.replaceAll('>', '\x01')}-->`;

/**
 * The opening script, whose requests read the supplied answers. `exactLaunchScript` marks them:
 * the script sets it before it asks, and the session clears it before its own first request.
 * A browser may show its stored page for a history visit without revalidating it, and a service
 * worker answers its page's requests, so both ask as ever.
 */
function supplied(script, answers) {
  const urls = JSON.stringify(answers.map(({ url }) => url)).replaceAll('<', '\\u003c');
  return `{const urls=performance.getEntriesByType('navigation')[0]?.type==='back_forward'||navigator.serviceWorker?.controller?[]:${urls},`
    + 'arrived=new Promise(done=>document.addEventListener(\'readystatechange\',()=>{const found=[];'
    + 'for(const at of [...document.documentElement.childNodes]){'
    + 'const [,i,cache,text]=at.nodeType===8&&/^exact-answer (\\d+) (.*)\\n([^]*)\\x02$/.exec(at.data.replaceAll(\'\\x01\',\'>\'))||[];'
    + 'if(i){at.remove();if(urls[i]===0)found[i]={status:200,headers:new Headers({\'cache-control\':cache}),text:async()=>text};}}done(found);},{once:true})),'
    + 'fetch=(url,options={})=>{const i=document.body.exactLaunchScript&&options.method===\'GET\'?urls.indexOf(url):-1;'
    + 'if(i<0)return globalThis.fetch(url,options);urls[i]=0;return arrived.then(found=>{const answer=!options.signal?.aborted&&found[i];delete found[i];return answer||globalThis.fetch(url,options);});};'
    + `${script}}`;
}

const scriptHash = text => `'sha256-${createHash('sha256').update(text).digest('base64')}'`;

/**
 * A server's reader of opening answers for the site at `origin`: the served document with the
 * answers it opens with, or null to send it as published.
 */
export function openingAnswers(origin) {
  let running = 0;
  return async ({ url, headers, rawHeaders }, { body, policy }) => {
    // A browser may open a page it fetched ahead long after its answers changed. A proxy may add a `Via` line of
    // its own, and `headers` keeps the last one.
    if (headers['sec-purpose'] || rawHeaders?.some(value => value.includes(VIA)) || running >= LIMITS.pages) return null;
    const html = body.toString('utf8'), at = html.indexOf(OPENING), from = at + OPENING.length;
    const to = html.indexOf(CLOSE, from), end = html.lastIndexOf('</html>');
    if (at < 0 || to < 0 || end < to) return null;
    const script = html.slice(from, to);
    const address = new URL(url, origin);
    const requests = openingRequests(script, address).filter(({ options }) => options.method === 'GET');
    const urls = new Set(requests.map(({ url }) => new URL(url, origin).href));
    if (!urls.size || requests.length > LIMITS.requests || urls.size !== requests.length) return null;
    const signal = AbortSignal.timeout(LIMITS.wait);
    running++;
    const answers = (await Promise.all(requests.map(request => answer(request, address, signal).catch(() => null)))).filter(Boolean);
    running--;
    if (!answers.length) return null;
    const opening = supplied(script, answers);
    const page = Buffer.from(html.slice(0, from) + opening + html.slice(to, end) + answers.map(comment).join('') + html.slice(end));
    return { body: page, policy: policy?.replace(scriptHash(script), scriptHash(opening)) };
  };
}
