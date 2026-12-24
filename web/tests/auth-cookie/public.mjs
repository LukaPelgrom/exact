import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';

export async function publicClient({publish, served, MANIFEST, until, account}) {
  const browser = await suiteBrowser('chromium', {});
  let out, challenge, onAuthorize, seed = '', exchanges = 0;
  const requests = [], leaked = [];
  const site = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
    const path = new URL(request.url).pathname;
    for (const name of ['Authorization', 'Exact-Login']) {
      if (request.headers.has(name)) leaked.push(path);
    }
    if (path === '/api/greeting') return Response.json({subject: 'guest'});
    if (!['/profile','/exact-oauth.html','/exact-oauth-worker.js'].includes(path)) {
      return new Response(null, {status: 404});
    }
    return new Response(await served(out, path), {headers: {
      'Content-Type': path.endsWith('.js') ? 'application/javascript' : 'text/html',
    }});
  }});
  const edits = [];
  const editor = Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
    const headers = {'Access-Control-Allow-Origin': site.url.origin,
      'Access-Control-Allow-Headers': 'Authorization, Content-Type'};
    if (request.method === 'OPTIONS') return new Response(null, {headers});
    assert.equal(new URL(request.url).pathname, '/api/edits');
    const authorization = request.headers.get('Authorization');
    edits.push(authorization);
    return Response.json({subject: authorization ? 'can edit' : 'public'}, {headers});
  }});
  const api = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
    const {pathname, searchParams: query} = new URL(request.url);
    const headers = {'Access-Control-Allow-Origin': site.url.origin,
      'Access-Control-Allow-Headers': 'Authorization, Content-Type'};
    if (request.method === 'OPTIONS') return new Response(null, {headers});
    if (request.headers.has('Exact-Login') || request.headers.has('Cookie')) leaked.push(pathname);
    const json = data => Response.json(data, {headers});
    if (pathname === '/authorize') {
      const redirect = new URL(query.get('redirect_uri'));
      assert.equal(redirect.href, site.url.origin + '/exact-oauth.html');
      const editing = query.get('client_id') === 'editor';
      assert.equal(query.get('client_id'), editing ? 'editor' : 'public-browser');
      assert.equal(query.get('resource'), editing ? 'https://example.org/edits' : 'https://example.org/books');
      assert.equal(query.get('code_challenge_method'), 'S256');
      assert.equal(query.get('prompt'), 'select_account');
      challenge = query.get('code_challenge');
      if (!editing) await onAuthorize?.();
      redirect.searchParams.set('state', seed === 'state' ? 'wrong' : query.get('state'));
      redirect.searchParams.set('iss', seed === 'issuer' ? site.url.origin : api.url.origin);
      redirect.searchParams.set('code', 'approved');
      return Response.redirect(redirect);
    }
    if (pathname === '/token') {
      exchanges++;
      const body = new URLSearchParams(await request.text());
      assert.equal(body.get('code'), 'approved');
      const editing = body.get('client_id') === 'editor';
      assert.equal(body.get('resource'), editing ? 'https://example.org/edits' : 'https://example.org/books');
      assert.equal(createHash('sha256').update(body.get('code_verifier')).digest('base64url'), challenge);
      return json({access_token: editing ? 'edit-only' : 'test-only', token_type: 'Bearer',
        expires_in: editing ? 60 : 300});
    }
    if (pathname === '/userinfo') {
      const auth = request.headers.get('Authorization');
      assert.ok(['Bearer test-only', 'Bearer edit-only'].includes(auth));
      if (auth === 'Bearer edit-only') {
        if (seed === 'denied') return new Response('private response', {headers, status: 401});
        if (seed === 'missing') return json({});
        if (seed === 'mismatch') return json({sub: 'someone-else'});
      }
      return json({sub: seed === 'other' ? 'other' : 'reader'});
    }
    assert.equal(pathname, '/api/me');
    const auth = request.headers.get('Authorization');
    requests.push(auth);
    return json({subject: auth ? 'private' : 'public'});
  }});
  try {
    const manifest = structuredClone(MANIFEST);
    Object.assign(manifest.auth, {issuer: api.url.origin, authorizationEndpoint: api.url.origin + '/authorize',
      userInfoEndpoint: api.url.origin + '/userinfo', tokenEndpoint: api.url.origin + '/token',
      resource: 'https://example.org/books', authorizationParameters: {prompt: 'select_account'},
      web: {kind: 'oauth2-pkce', origin: api.url.origin, clientId: 'public-browser',
        additionalClients: [{clientId: 'editor', origin: editor.url.origin, resource: 'https://example.org/edits'}]}});
    const source = readFileSync(join(import.meta.dir, 'routed.contract'), 'utf8')
      .replace('      text receipt', '      text (match signInAttempt { case some(x) => x.message, case none => "" }) testId="outcome"\n      text receipt')
      .replace('source whoAmI', 'source edits() -> Profile:\n  url "' + editor.url.origin + '/api/edits"\n\nsource whoAmI')
      .replace('  resource hello', '  resource editsList = edits() as shape Profile\n  resource hello')
      .replace('      text profile.subject', '      text editsList.subject testId="edits"\n      text profile.subject')
      .replace('  origin serving\n  url "/api/me"', '  url "' + api.url.origin + '/api/me"');
    out = publish('public', source, manifest);
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(site.url.origin + '/profile');
    await until(page, 'signed-out');
    await until(page, 'public', 'profile');
    const worker = page.workers().find(w => w.url().endsWith('/exact-oauth-worker.js'));
    const clock = await worker.evaluateHandle(workerClock);
    const expire = () => clock.evaluate(advance => advance(60000));
    const cancelled = 'Sign-in failed or was cancelled';
    for (const [failure, count, message] of [
      ['issuer', 0, cancelled],
      ['state', 0, cancelled],
      ['denied', 2, "Check that UserInfo accepts the API's access token and allows requests from this origin."],
      ['missing', 2, 'UserInfo must return a nonempty sub.'],
      ['mismatch', 2, 'Sign in to the same account for every client. UserInfo must return the same sub for each one.'],
    ]) {
      seed = failure;
      const before = exchanges;
      const next = page.waitForEvent('popup');
      await page.getByTestId('sign-in').click();
      const popup = await next;
      if (!popup.isClosed()) await popup.waitForEvent('close');
      await until(page, 'public', 'profile');
      await until(page, 'signed-out');
      assert.equal(await page.getByTestId('outcome').textContent(), message);
      assert.equal(exchanges - before, count);
      assert.ok([...requests, ...edits].every(a => a === null));
    }
    seed = '';
    await page.getByTestId('sign-in').click();
    await until(page, 'reader', 'subject');
    await until(page, 'private', 'profile');
    await until(page, 'can edit', 'edits');
    assert.equal(exchanges, 8);
    assert.ok(edits.includes('Bearer edit-only'));
    assert.ok(!edits.includes('Bearer test-only') && !requests.includes('Bearer edit-only'));
    assert.ok(requests.includes('Bearer test-only'));
    await account(page, 'write', 'draft', 'pending');
    await expire();
    await until(page, 'signed-out');
    await until(page, 'public', 'profile');
    await until(page, 'public', 'edits');
    await assert.rejects(account(page, 'read', 'draft'), /signed out/);
    seed = 'other';
    await page.getByTestId('sign-in').click();
    await until(page, 'other', 'subject');
    assert.equal(await account(page, 'read', 'draft'), null);
    await page.getByTestId('sign-out').click();
    await until(page, 'signed-out');
    await until(page, 'public', 'profile');
    await until(page, 'public', 'edits');
    assert.equal(edits.at(-1), null);
    assert.equal(requests.at(-1), null);
    seed = '';
    await page.getByTestId('sign-in').click();
    await until(page, 'reader', 'subject');
    assert.equal(await account(page, 'read', 'draft'), 'pending');
    // Expiring the old login while the popup is open must leave the new attempt intact.
    onAuthorize = expire;
    seed = 'other';
    await page.getByTestId('sign-in').click();
    await until(page, 'other', 'subject');
    assert.equal(await account(page, 'read', 'draft'), null);
    await page.reload();
    await until(page, 'signed-out');
    await until(page, 'public', 'profile');
    assert.deepEqual(leaked, []);
    assert.deepEqual(errors, []);
  } finally {
    site.stop(true);
    api.stop(true);
    editor.stop(true);
    await browser.close();
  }
}

// Advance only the worker. A session read or an API request would itself check expiry.
function workerClock() {
  let now = Date.now(), id = 0;
  const timers = new Map();
  Date.now = () => now;
  self.setTimeout = (run, ms) => {
    timers.set(++id, {run, at: now + ms});
    return id;
  };
  self.clearTimeout = key => timers.delete(key);
  return ms => {
    now += ms;
    for (const [key, {at, run}] of [...timers]) {
      if (at <= now && timers.delete(key)) run();
    }
  };
}
