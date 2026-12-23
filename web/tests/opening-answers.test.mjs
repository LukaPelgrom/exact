// The server's half of LLP 1153.005: which answers travel with a page, and that every other
// page is sent as published. `opening-answers-browser.test.mjs` reads the pages in a browser.
import assert from 'node:assert/strict';
import {afterAll, beforeAll, test} from 'bun:test';
import {createHash} from 'node:crypto';
import {createServer} from 'node:http';
import {brotliDecompressSync} from 'node:zlib';
import {compressionCache, serveStatic} from '../serve/serve.mjs';
import {LIMITS, openingAnswers} from '../serve/opening-answers.mjs';

const listen = async handler => {
  const server = createServer(handler);
  await new Promise(done => server.listen(0, '127.0.0.1', done));
  return {server, origin: 'http://127.0.0.1:' + server.address().port};
};
const json = {'content-type': 'application/json', 'access-control-allow-origin': '*'};
let api, asked = [], replies;
beforeAll(async () => {
  api = await listen((request, response) => {
    asked.push({path: request.url, method: request.method, headers: request.headers});
    const {status = 200, headers = json, body = '{}', wait = 0, open} = replies[request.url] ?? {};
    setTimeout(() => response.writeHead(status, headers)[open ? 'write' : 'end'](body), wait);
  });
});
afterAll(() => {
  api.server.closeAllConnections();
  api.server.close();
});

// A page whose opening script asks for `calls`, each a script expression for a path, and then
// needs its page, as a script that also holds the session does.
const page = (...calls) => {
  const asks = calls.map(call => {
    const {path, method = 'GET', header = 'accept', value = 'application/json', signal} = typeof call === 'string' ? {path: call} : call;
    return `fetch(${path.startsWith('globalThis') ? '' : JSON.stringify(api.origin) + '+'}${path},{method:${JSON.stringify(method)},headers:[['${header}',${JSON.stringify(value)}]],signal:${signal}}).catch(()=>{});`;
  }).join('');
  return `<!doctype html><title>Page</title><body><main></main><script data-exact-route-requests>(()=>{${asks}})();`
    + '(()=>{document.currentScript.parentElement.append("never on the server");})();</script><script>second()</script></body></html>';
};
const hash = text => `'sha256-${createHash('sha256').update(text).digest('base64')}'`;
const scripts = html => [...html.matchAll(/<script(?![^>]*application\/json)[^>]*>([^]*?)<\/script>/g)].map(([, body]) => body);
const policy = html => `script-src 'self' ${scripts(html).map(hash).join(' ')}; object-src 'none'`;
const answersIn = html => [...html.slice(html.indexOf('</body>')).matchAll(/<!--exact-answer (\d+) (.*)\n([^]*?)\x02-->/g)]
  .map(([, , cache, body]) => ({cache, body}));

/** Serves `html` at `path`, with the page's answers unless `answers` replaces their reader. */
async function serve(html, {path = '/', headers = {}, answers, method = 'GET', status = 200, compression = null} = {}) {
  asked = [];
  let site;
  const publication = () => ({status, found: {route: '/index.html', body: Buffer.from(html), policy: policy(html)}});
  site = await listen((request, response) => {
    if (request.url !== path) asked.push({path: request.url, headers: request.headers});
    if (request.url === '/own') return void response.writeHead(200, {'content-type': 'application/json'}).end('"own"');
    serveStatic('.', request, response, null, compression, publication, answers === undefined ? openingAnswers(site.origin) : answers);
  });
  try {
    const response = await fetch(site.origin + path, {method, headers: {'accept-encoding': 'identity', ...headers}, decompress: false});
    return {origin: site.origin, response, body: Buffer.from(await response.arrayBuffer())};
  } finally {
    site.server.close();
  }
}

test('a page carries the answers its opening script asks for at its address', async () => {
  replies = {
    '/list': {body: '["--></script>"]', headers: {...json, 'cache-control': 'max-age=5'}},
    '/item/a%20b': {body: '{"id":"a b"}', headers: {...json, 'access-control-allow-origin': '*', vary: 'Origin, Accept-Encoding'}},
  };
  const html = page('"/list"', '"/item/"+location.pathname.split("/")[2]', {path: 'globalThis.origin+"/own"', header: 'x-edition'}, {path: '"/list"', method: 'POST'});
  const {origin, response, body} = await serve(html, {path: '/items/a%20b?q=1', headers: {cookie: 'session=1'}});
  const text = body.toString();
  assert.deepEqual(answersIn(text), [
    {cache: 'max-age=5', body: '["--\x01</script\x01"]'},
    {cache: '', body: '{"id":"a b"}'},
    {cache: '', body: '"own"'},
  ]);
  assert.deepEqual(asked.map(({path}) => path).sort(), ['/item/a%20b', '/list', '/own']);
  for (const {path, headers} of asked) {
    const own = path === '/own';
    assert.equal(headers[own ? 'x-edition' : 'accept'], 'application/json');
    assert.equal(headers.origin, own ? undefined : origin, 'another site sees this one ask');
    assert.equal(headers.referer, origin + (own ? '/items/a%20b?q=1' : '/'));
    assert.equal(headers.cookie, undefined);
  }
  assert.ok(text.endsWith('\x02--></html>'), 'the answers follow the body');
  assert.equal(response.headers.get('content-security-policy'), policy(text), 'the policy names the scripts sent');
  assert.equal(response.headers.get('cache-control'), 'no-cache');
});

test('a supplied page revalidates while its answers stay the same', async () => {
  replies = {'/list': {body: '[1]'}};
  const html = page('"/list"');
  const first = await serve(html), etag = first.response.headers.get('etag');
  const again = await serve(html, {headers: {'if-none-match': etag}});
  assert.equal(again.response.status, 304);
  assert.equal(again.body.length, 0);
  assert.equal(asked.length, 1, 'the upstream is asked on every visit');
  replies = {'/list': {body: '[2]'}};
  const changed = await serve(html, {headers: {'if-none-match': etag}});
  assert.equal(changed.response.status, 200);
  assert.equal(answersIn(changed.body.toString())[0].body, '[2]');
  const encoded = await serve(html, {headers: {'accept-encoding': 'br'}, compression: compressionCache()});
  assert.equal(encoded.response.headers.get('content-encoding'), 'br');
  assert.deepEqual(brotliDecompressSync(encoded.body), changed.body);
});

test('an answer the browser would read differently stays with the browser', async () => {
  const other = {...json, 'access-control-allow-origin': 'https://other.example'};
  const refusals = {
    'an error status': {status: 503},
    'a reader of another site': {headers: other},
    'no cross-origin permission': {headers: {'content-type': 'application/json'}},
    'an answer per visitor': {headers: {...json, vary: 'Accept-Language'}},
    'an answer per request': {headers: {...json, vary: '*'}},
    'another type': {headers: {...json, 'content-type': 'text/plain'}},
    'a sequence of values': {headers: {...json, 'content-type': 'application/json-seq'}},
    'a character a document replaces': {body: '"\0"'},
    'a character that stands for another': {body: '"\x01"'},
    'the character that ends an answer': {body: '[1]\x02'},
    'a redirect': {status: 302, headers: {...json, location: '/list'}},
    'a large answer': {body: '"' + 'x'.repeat(LIMITS.bytes) + '"'},
    'a late answer': {wait: LIMITS.wait + 200},
    'an answer without an end': {body: '[1', open: true},
  };
  const names = Object.keys(refusals);
  replies = {'/list': {body: '[1]'}, ...Object.fromEntries(names.map((name, i) => ['/refused/' + i, refusals[name]]))};
  await Promise.all(names.map(async (name, i) => {
    const refused = `"/refused/${i}"`, alone = page(refused);
    assert.equal((await serve(alone)).body.toString(), alone, name + ' leaves the page as published');
    const {body} = await serve(page(refused, '"/list"'));
    assert.deepEqual(answersIn(body.toString()).map(({body}) => body), ['[1]'], name + ' refuses its own answer alone');
  }));
});

test('a secure site leaves an insecure address to the browser, which refuses it', async () => {
  asked = [];
  assert.equal(await openingAnswers('https://site.example')({url: '/', headers: {}}, {body: Buffer.from(page('"/list"'))}), null);
  assert.equal(asked.length, 0);
});

test('a page is sent as published without the option and where it makes no request to supply', async () => {
  replies = {'/list': {body: '[1]'}};
  const ordinary = page('"/list"');
  const pages = [
    [ordinary, {answers: null}],
    [ordinary, {answers: () => Promise.reject(new Error('no answers'))}],
    [ordinary, {headers: {'sec-purpose': 'prefetch'}}],
    [ordinary, {status: 404}],
    [page(), {}],
    [page({path: '"/list"', method: 'POST'}), {}],
    [page({path: '"/list"', header: 'x-edition'}), {}],
    [page({path: '"/list"', value: 'application/json; profile="late"'}), {}],
    [page({path: '"/list"', value: 'application/json, '.repeat(8)}), {}],
    [page('"/list"', '"/./list"'), {}],
    [page(...Array.from({length: LIMITS.requests + 1}, (_, i) => `"/list?${i}"`)), {}],
    ['<!doctype html><title>Plain</title><body><main></main></body></html>', {}],
  ];
  for (const [html, options] of pages) {
    assert.equal((await serve(html, options)).body.toString(), html);
    assert.equal(asked.length, 0);
  }
});

test('a page whose data is a page of the site asks once', async () => {
  const html = page('globalThis.origin+"/other"');
  assert.equal((await serve(html)).body.toString(), html);
  assert.deepEqual(asked.map(({path}) => path), ['/other']);
  const own = new Headers(asked[0].headers).get('via');
  replies = {'/list': {body: '[1]'}};
  const read = (...via) => openingAnswers('http://site.example')({url: '/', headers: {via: '1.1 edge'},
    rawHeaders: via.flatMap(value => ['Via', value])}, {body: Buffer.from(page('"/list"'))});
  assert.ok(await read('1.1 edge'));
  assert.equal(await read(own, '1.1 edge'), null, 'a proxy adds a line of its own');
});

test('a server prepares a limited number of pages at once', async () => {
  replies = {'/list': {body: '[1]', wait: 20}};
  const read = openingAnswers('http://site.example'), found = {body: Buffer.from(page('"/list"'))};
  const visits = count => Promise.all(Array.from({length: count}, () => read({url: '/', headers: {}}, found)));
  assert.equal((await visits(LIMITS.pages + 1)).filter(Boolean).length, LIMITS.pages);
  assert.equal((await visits(1)).filter(Boolean).length, 1, 'a finished page makes room for another');
});

test('the opening script takes each answer once, and none for a request it abandoned', async () => {
  replies = {'/list': {body: '[">"]'}, '/left': {body: '[2]'}};
  const {body} = await serve(page('"/list"', {path: '"/left"', signal: 'globalThis.left'}));
  const html = body.toString(), fetched = [];
  let arrive;
  const comments = [...html.matchAll(/<!--([^]*?)-->/g)].map(([, data]) => ({nodeType: 8, data, remove() {}}));
  const document = {body: {exactLaunchScript: true}, documentElement: {childNodes: comments}, addEventListener: (_, run) => arrive = run};
  const own = {fetch: (url, {signal}) => (fetched.push([new URL(url).pathname, signal?.aborted]), new Promise(() => {})), left: AbortSignal.abort()};
  // The page helper's scripts keep no reply, so ask again from inside the block they run in.
  const script = scripts(html)[0].replace('(()=>{document.currentScript', 'took(fetch(' + JSON.stringify(api.origin + '/list') + ',{method:"GET"}));(()=>{document.currentScript');
  assert.throws(() => new Function('document', 'performance', 'navigator', 'globalThis', 'took', script)(
    document, {getEntriesByType: () => []}, {}, own, () => {}), /currentScript/);
  assert.deepEqual(fetched, [['/list', undefined]], 'the second request for an answer is made');
  arrive();
  await Bun.sleep(0);
  assert.deepEqual(fetched.slice(1), [['/left', true]], 'an abandoned request ends as the browser ends it');
});

test('the server command takes the site as an origin', () => {
  for (const args of [['--page-data', 'example.com', '--publication', '.'], ['--page-data', 'https://example.com/app', '--publication', '.'],
    ['--page-data', 'https://example.com', '.']]) {
    const run = Bun.spawnSync([process.execPath, new URL('../serve/serve.mjs', import.meta.url).pathname, ...args], {stderr: 'pipe'});
    assert.equal(run.exitCode, 2);
    assert.match(run.stderr.toString(), /--page-data takes the origin visitors open the site at/);
  }
});
