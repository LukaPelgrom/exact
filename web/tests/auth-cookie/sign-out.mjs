import assert from 'node:assert/strict';

// Observe the notice at its sender. For local flows, catch even an attempted
// navigation to an origin that cannot serve a document.
async function watch(tab) {
  await tab.addInitScript(() => {
    const post = BroadcastChannel.prototype.postMessage;
    window.notices = [];
    window.visits = [];
    BroadcastChannel.prototype.postMessage = function (message) {
      post.call(this, message);
      notices.push(message.sure);
    };
    navigation.addEventListener('navigate', event => {
      if (event.navigationType === 'traverse') return;
      if (window.allowLogout) {
        sessionStorage.atDeparture = JSON.stringify(notices);
        sessionStorage.destination = event.destination.url;
      } else {
        visits.push(event.destination.url);
        event.preventDefault();
        event.stopImmediatePropagation();
      }
    }, {capture: true});
  });
}

const stayed = async (tab, why) => assert.deepEqual(await tab.evaluate(() => visits), [], why);

export function signOutCases({backend, openTab, install, until, text, pressed, held, account, hold, waiting, release, issuer, channel}) {
  async function signedIn(context, violations) {
    await install(context, 'first');
    const tab = await openTab(context, violations, '/', watch);
    await until(tab, 'first', 'greeting');
    return tab;
  }

  async function confirmedLogout(context, violations) {
    const tab = await signedIn(context, violations);
    const peer = await openTab(context, violations, '/profile', watch);
    await until(peer, 'first', 'profile');
    await pressed(peer, 'copy');
    await until(peer, 'first', 'draft');
    await tab.evaluate(() => notices.length = 0);
    const home = tab.url(), destination = new URL('/logout', home).href;
    backend.signOut.location = '/logout';
    const check = held();
    await tab.route('**/auth/session', async route => {
      await check.promise;
      await route.continue();
    }, {times: 1});
    const checking = tab.waitForRequest('**/auth/session');
    try {
      await pressed(tab, 'sign-out');
      await checking;
      await stayed(tab, 'navigated before confirmation');
      assert.deepEqual(await tab.evaluate(() => notices), [false]);
      for (const page of [tab, peer]) {
        await until(page, 'signed-out');
        assert.equal(await account(page, 'partition'), null);
        assert.equal(await text(page, 'greeting'), '');
      }
      assert.equal(await text(peer, 'draft'), '');
      assert.equal(await text(peer, 'profile'), '');
      await tab.evaluate(() => window.allowLogout = true);
    } finally {
      check.release();
    }
    await until(peer, 'anonymous', 'greeting');
    await stayed(peer, 'peer followed sign-out');
    assert.equal(await text(peer, 'state'), 'signed-out');
    assert.equal(await text(peer, 'profile'), '');
    assert.equal(await text(peer, 'draft'), '');
    await tab.waitForURL(destination, {timeout: 10000});
    assert.equal(await tab.locator('body').innerText(), 'No referrer');
    assert.equal(await tab.evaluate(() => sessionStorage.atDeparture), '[false,true]');
    assert.equal(backend.askedSince(0, '/logout').length, 1);
    await tab.goBack();
    await until(tab, 'anonymous', 'greeting');
    assert.equal(await text(tab, 'state'), 'signed-out');
    assert.equal(await text(tab, 'subject'), '');
    assert.equal(tab.url(), home);
  }

  async function localLogout(context, violations) {
    const tab = await signedIn(context, violations);
    const warnings = [];
    tab.on('console', m => {
      if (m.text().includes('rejected sign-out location')) warnings.push(m.text());
    });
    const replies = [
      [issuer + '/logout', 'account origin'],
      ['https://elsewhere.example/logout', 'account origin'],
      [tab.url().replace('://', '://user@'), 'credentials'],
      ['blob:' + tab.url() + 'id', 'HTTPS'],
      ['https://[', 'URL'],
      [42, 'URL'],
      ['  ', 'URL'],
      [undefined],
      ['/logout', undefined, false],
    ];
    for (const [location, reason, ok = true] of replies) {
      backend.signOut = {ok, location};
      const checked = tab.waitForResponse('**/auth/session');
      await pressed(tab, 'sign-out');
      await checked;
      await until(tab, 'anonymous', 'greeting');
      assert.equal(await text(tab, 'state'), 'signed-out');
      await stayed(tab, 'followed a rejected or unsuccessful sign-out');
      if (reason && backend.development) assert.match(warnings.shift() ?? '', new RegExp(reason));
      assert.deepEqual(warnings, []);
    }
  }

  async function staleLogout(context, violations) {
    const tab = await signedIn(context, violations);
    backend.signOut.location = '/logout';
    await tab.route('**/auth/sign-out', async route => {
      const response = await route.fetch();
      await route.fulfill({response, headers: {...response.headers(), 'exact-login': 'changed'}});
    });
    await pressed(tab, 'sign-out');
    await until(tab, 'anonymous', 'greeting');
    await stayed(tab, 'followed a sign-out with the wrong generation');
  }

  async function failedLogoutCheck(context, violations) {
    const tab = await signedIn(context, violations);
    backend.signOut.location = '/logout';
    await tab.route('**/auth/session', route => route.fulfill({
      headers: {'Exact-Login': 'none', 'Cache-Control': 'no-store'}, json: {state: 'signed-out', subject: ''},
    }), {times: 1});
    await pressed(tab, 'sign-out');
    await until(tab, 'error');
    await stayed(tab, 'continued after a malformed session');
    const peer = await openTab(context, violations);
    await until(peer, 'anonymous', 'greeting');
    await until(tab, 'anonymous', 'greeting');
    await stayed(tab, 'retried a discarded location');
  }

  async function unconfirmedLogout(context, violations) {
    const tab = await signedIn(context, violations);
    backend.signOut.location = '/logout';
    // A successful POST leaves its incoming login in place.
    await tab.route('**/auth/sign-out', route => route.fulfill({
      headers: {'Exact-Login': route.request().headers()['exact-login']},
      json: {...backend.signOut, ok: true, message: '', code: '', retryable: false},
    }));
    await pressed(tab, 'sign-out');
    await until(tab, 'error');
    assert.match(await text(tab, 'error'), /contradicts a login change/);
    await stayed(tab, 'continued a contradictory login');
  }

  async function interveningLogin(context, violations) {
    const tab = await signedIn(context, violations);
    backend.signOut.location = '/logout';
    // Let the exclusive POST finish, then pause the shared session read.
    await hold(tab, 'LockManager', 'request', 'Check', 1);
    await pressed(tab, 'sign-out');
    await waiting(tab, 'Check');
    await install(context, 'second');
    await release(tab, 'Check');
    await until(tab, 'error');
    assert.match(await text(tab, 'error'), /contradicts a login change/);
    await stayed(tab, 'continued after a new login');
  }

  async function holdLogoutBody(tab, location, during) {
    const body = backend.signOutBody = held();
    backend.signOut.location = location;
    const headers = tab.waitForResponse('**/auth/sign-out');
    try {
      await pressed(tab, 'sign-out');
      await headers;
      backend.signOutBody = null;
      backend.signOut = {};
      await during();
    } finally {
      body.release();
    }
  }

  async function delayedLogoutBody(context, violations) {
    const tab = await signedIn(context, violations);
    await tab.evaluate(name => {
      notices.length = 0;
      window.heard = [];
      new BroadcastChannel(name).onmessage = ({data}) => {
        if (data.sure) heard.push(data.subject);
      };
    }, channel);
    await holdLogoutBody(tab, '/logout', async () => {
      const peer = await openTab(context, violations);
      await until(peer, 'anonymous', 'greeting');
      backend.next = 'second';
      await pressed(peer, 'sign-in');
      await until(peer, 'second', 'greeting');
      await pressed(peer, 'sign-out');
      await until(peer, 'anonymous', 'greeting');
      await tab.waitForFunction(() => heard.length >= 3);
      assert.deepEqual(await tab.evaluate(() => heard), ['', 'second', '']);
      assert.deepEqual(await tab.evaluate(() => notices), [false]);
    });
    await until(tab, 'anonymous', 'greeting');
    assert.equal(await text(tab, 'state'), 'signed-out');
    assert.deepEqual(await tab.evaluate(() => notices), [false, true]);
    await stayed(tab, 'followed a delayed sign-out after a peer changed accounts');
  }

  // The callback sets the cookie before the returning document can announce it.
  // Use the page without a greeting request, which would also check the new cookie.
  async function unannouncedLoginDuringLogout(context, violations) {
    await install(context, 'first');
    const tab = await openTab(context, violations, '/leaving', watch);
    await tab.waitForFunction(() => notices.includes(true));
    const home = new URL('/', tab.url()).href;
    backend.signOut.location = '/logout';
    await tab.evaluate(() => window.allowLogout = true);
    await hold(tab, 'Response', 'json', 'Session');
    const check = tab.waitForResponse('**/auth/session');
    await pressed(tab, 'sign-out');
    await waiting(tab, 'Session');
    assert.equal((await check).headers()['exact-login'], 'none');
    const provider = await context.newPage();
    await provider.goto(home + 'auth/provider?subject=second&hold', {waitUntil: 'commit'});
    await release(tab, 'Session');
    await tab.waitForURL(home, {timeout: 10000});
    await until(tab, 'second', 'greeting');
    assert.equal(tab.url(), home);
    assert.equal(await tab.evaluate(() => sessionStorage.destination), home + 'logout');
    assert.deepEqual(backend.askedSince(0, '/logout').map(call => call.subject), ['second']);
  }

  async function unroutedLogout(context, violations) {
    const tab = await signedIn(context, violations);
    const home = tab.url();
    await holdLogoutBody(tab, 'logout', () => tab.evaluate(() => {
      window.allowLogout = true;
      history.replaceState(null, '', '/nested/page');
    }));
    await tab.waitForURL('**/logout', {timeout: 10000});
    assert.equal(tab.url(), home + 'logout');
    assert.equal(await tab.locator('body').innerText(), 'No referrer');
  }

  async function issuerSignIn(context, violations) {
    const tab = await openTab(context, violations);
    await until(tab, 'anonymous', 'greeting');
    backend.flow = 'to';
    backend.location = issuer + '/authorize';
    await tab.route(backend.location, route => route.fulfill({body: 'Issuer'}));
    await pressed(tab, 'sign-in');
    await tab.waitForURL(backend.location, {timeout: 10000});
    assert.equal(await tab.locator('body').innerText(), 'Issuer');
  }

  // An arrival replaces a pending confirmation. Even another signed-out
  // answer cannot inherit the URL.
  async function supersededLogout(context, violations) {
    const tab = await signedIn(context, violations);
    backend.signOut.location = '/logout';
    const heldCheck = held();
    await tab.route('**/auth/session', route => heldCheck.release(route), {times: 1});
    await pressed(tab, 'sign-out');
    const old = await heldCheck.promise;
    const response = await old.fetch();
    const peer = await openTab(context, violations);
    await until(peer, 'anonymous', 'greeting');
    await until(tab, 'anonymous', 'greeting');
    await old.fulfill({response});
    await stayed(tab, 'continued a superseded sign-out');
  }

  async function sessionStates(context, violations, direct) {
    await install(context, 'first');
    const tab = await openTab(context, violations, direct ? '/leaving' : '/', watch);
    await tab.waitForFunction(() => notices.includes(true));
    backend.signOut.location = '/logout';
    for (const [state, error] of [['unknown', ''], ['signed-out', 'unavailable']]) {
      await tab.route('**/auth/session', route => route.fulfill({
        headers: {'Exact-Login': 'none', 'Cache-Control': 'no-store'}, json: {state, subject: '', error},
      }), {times: 1});
      await tab.evaluate(() => notices.length = 0);
      await pressed(tab, 'sign-out');
      await tab.waitForFunction(() => notices.includes(true));
      await stayed(tab, 'continued without explicit sign-out');
    }
    await tab.evaluate(() => window.allowLogout = true);
    await pressed(tab, 'sign-out');
    await tab.waitForURL('**/logout', {timeout: 10000});
  }

  const routed = {confirmedLogout, localLogout, unconfirmedLogout, supersededLogout,
    interveningLogin, delayedLogoutBody, failedLogoutCheck, staleLogout,
    logoutState: (context, violations) => sessionStates(context, violations, false)};
  const plain = {unroutedLogout, issuerSignIn, unannouncedLoginDuringLogout,
    directLogoutState: (context, violations) => sessionStates(context, violations, true)};
  const seeds = edit => ({
    'logout on POST': [confirmedLogout, edit('accountAsk(logout);', 'if(logout)location.assign(logout);accountAsk(logout);'),
      [], /navigated before confirmation/],
    'logout on any origin': [localLogout, edit('next.origin===accountOrigin', 'true'),
      [], /followed a rejected/],
    'logout in peers': [confirmedLogout, edit('if(accountTell===true&&logout)', "if(!accountTell&&!seen.subject)location.assign('/logout');if(accountTell===true&&logout)"),
      [], /peer followed sign-out/],
    'logout without confirmation': [routed.logoutState, edit("raw.state==='signed-out'&&raw.subject===''&&raw.error===''&&", ''),
      [], /continued without explicit sign-out/],
    'logout on a later read': [supersededLogout, edit('request.ask===accountLease?.ask&&', '',
      'accountAsked++;\n  if(accountLease)accountLease.logout=null;', 'accountAsked++;'),
      [], /continued a superseded sign-out/],
    'logout after a peer change': [delayedLogoutBody, edit('post.superseded=true;', ''),
      [], /followed a delayed sign-out/],
  });
  return {routed, plain, seeds};
}
