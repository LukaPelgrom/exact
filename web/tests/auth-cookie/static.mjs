// Serve the document and the cookie API on separate loopback ports.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {login, session, withLogin} from './login.mjs';

export async function staticSite({publish, served, MANIFEST, until}) {
  const browser = await suiteBrowser('chromium', {});
  let html;
  const anonymous = [];
  const site = Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
    if (new URL(request.url).pathname.startsWith('/api/')) {
      anonymous.push([request.headers.get('Cookie'), request.headers.get('Exact-Login')]);
      return Response.json({subject: 'public'});
    }
    return new Response(html, {headers: {'Content-Type': 'text/html'}});
  }});
  const user = login('alice');
  const api = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/logout') return new Response(request.headers.get('referer') ?? 'No referrer');
    if (request.headers.get('Origin') !== site.url.origin) return new Response(null, {status: 403});
    const current = request.headers.get('Cookie')?.includes('session=active') ? user : null;
    const response = request.method === 'OPTIONS' ? new Response(null, {status: 204})
      : path === '/auth/session' ? session(current) : await withLogin(request, current, () => {
        const name = request.headers.get('X-Exact-Account');
        if (request.method !== 'POST' || !((path === '/auth/sign-in' && name === 'exactSignIn')
            || (path === '/auth/sign-out' && name === 'exactSignOut'))) return new Response(null, {status: 403});
        const value = name === 'exactSignIn' ? 'active' : 'expired';
        const location = name === 'exactSignOut' ? '/logout' : undefined;
        return Response.json({ok: true, code: '', message: '', retryable: false, location},
          {headers: {'Set-Cookie': `session=${value}; HttpOnly; SameSite=Strict; Path=/`}});
      });
    for (const [key, value] of Object.entries({
      'Allow-Origin': site.url.origin, 'Allow-Credentials': 'true', 'Allow-Methods': 'GET, POST',
      'Allow-Headers': 'Exact-Login, X-Exact-Account, Content-Type', 'Expose-Headers': 'Exact-Login',
    })) response.headers.set('Access-Control-' + key, value);
    return response;
  }});
  try {
    const manifest = structuredClone(MANIFEST);
    manifest.auth.web.origin = api.url.origin;
    const source = readFileSync(join(import.meta.dir, 'routed.contract'), 'utf8');
    html = await served(publish('static', source, manifest), '/profile');
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.goto(site.url.origin + '/profile');
    await until(page, 'signed-out');
    await page.getByTestId('sign-in').click();
    await until(page, 'alice', 'subject');
    await page.reload();
    await until(page, 'alice', 'subject');
    await until(page, 'public', 'profile');
    assert.equal(await page.evaluate(() => document.cookie), '');
    assert.ok(anonymous.length > 0);
    for (const headers of anonymous) assert.deepEqual(headers, [null, null]);
    await page.getByTestId('sign-out').click();
    await page.waitForURL(api.url.origin + '/logout');
    assert.equal(await page.locator('body').innerText(), 'No referrer');
    await page.goBack();
    await until(page, 'signed-out');
  } finally {
    api.stop(true);
    site.stop(true);
    await browser.close();
  }
}
