import { test, expect } from 'bun:test';
import { staticPublication } from '../../serve/static-publication.mjs';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { Script } from 'node:vm';

// Links from an app to pages that another server owns on the same origin.
export function registerSiblingPaths(build, visit, cli) {
  function siblingSite(name, source, options = {}, dev = false) {
    const manifest = {app: {id:'dev.exact.paths', name:'Paths'}, web_routes: {external_paths:['/docs'], ...options}};
    const {result, out} = build(name, source, dev, {'app.json':JSON.stringify(manifest)});
    const checked = Bun.spawnSync([cli, 'check', 'web', join(out, '..', 'app.contract'), '--json']);
    for (const run of [checked, result]) expect(run.exitCode, run.stdout.toString()).toBe(0);
    writeFileSync(out + '.json', result.stdout);
    const readFile = file => readFileSync(join(out, file), 'utf8');
    const {files, regions} = JSON.parse(result.stdout).result;
    for (const {file} of files) if (file.endsWith('.html')) {
      for (const [, attrs, code] of readFile(file).matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/g)) {
        if (attrs.includes('importmap')) continue;
        const src = attrs.match(/src="([^"]+)"/)?.[1];
        new Script(src ? readFile(src) : code, {filename: src || file});
      }
    }
    const serve = regions && !regions.continuation ? null : staticPublication(out);
    return async run => visit(null, run, async path => {
      if (options.external_exact?.includes(path) || ['/docs/two', '/docs/intro', '/docs'].includes(path)) {
        return new Response('<h1>Sibling</h1>', {headers:{'content-type':'text/html'}});
      }
      if (!serve) {
        if (path === '/order') {
          const body = readFile('order/index.html');
          const boot = 'api=_boot(1,iu)';
          if (!body.includes(boot)) throw Error('Expected a deferred boot');
          return new Response(body.replace(boot, "sessionStorage.boot='yes';" + boot), {headers:{'content-type':'text/html'}});
        }
        const file = path === '/' ? 'index.html' : path.slice(1);
        return files.some(row => row.file === file)
          ? new Response(Bun.file(join(out, file))) : new Response(null, {status:404});
      }
      const {status, found} = await serve(path);
      const type = path.endsWith('.js') ? 'text/javascript' : 'text/html';
      return new Response(found?.body, {status, headers:{'content-type':type}});
    });
  }

  test('external exact paths leave all three link forms to the browser beside local pages', async () => {
    const paths = ['/', '/de', '/domain-extensions/statistics'];
    const links = paths.map((path, i) => `      link href="${path}?a=%20#top":
        text "Literal ${i}"
      text "[Markdown ${i}](${path}#top)" markup="markdown"
`).join('');
    const site = siblingSite('exact-siblings', `routes nav:
  lookup "/de/whois-lookup" render=build
  domain "/domain-extensions/:tld" render=build pages=["com", "org"]
  redirect "/old" -> lookup
  notfound render=build
component App:
  state dest = "/old"
  action change(value: string):
    dest = value
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      h1 top(nav).name
      input aria-label="Address" value=dest input=change
      link href=dest:
        text "Changed"
      link href="/domain-extensions/com":
        text "Domain"
      link href="/old":
        text "Redirect"
${links}`, {external_paths:[], external_exact:paths});
    await site(async (page, url) => {
      const start = url.origin + '/de/whois-lookup';
      const requests = [];
      page.on('request', request => {
        const {pathname} = new URL(request.url());
        if (request.resourceType() === 'document' || paths.includes(pathname)) {
          requests.push([request.resourceType(), pathname]);
        }
      });
      for (const [i, path] of paths.entries()) {
        for (const [name, suffix] of [
          [`Literal ${i}`, '?a=%20#top'],
          ['Changed', '?b=2#next'],
          [`Markdown ${i}`, '#top'],
        ]) {
          requests.length = 0;
          await page.goto(start);
          if (name === 'Changed') await page.getByLabel('Address').fill(path + suffix);
          await page.getByRole('link', {name, exact:true}).click();
          expect(page.url()).toBe(url.origin + path + suffix);
          expect(await page.locator('h1').innerText()).toBe('Sibling');
          expect(requests).toEqual([['document', '/de/whois-lookup'], ['document', path]]);
        }
      }
      await page.goto(start);
      requests.length = 0;
      for (const [name, path, heading] of [
        ['Domain', '/domain-extensions/com', 'domain'],
        ['Redirect', '/de/whois-lookup', 'lookup'],
      ]) {
        await page.getByRole('link', {name, exact:true}).click();
        await page.getByRole('heading', {name:heading, exact:true}).waitFor();
        expect(page.url()).toBe(url.origin + path);
        expect(requests).toEqual([]);
      }
    });
  }, 30000);

  const shellSource = `routes nav:
  home "/"
  local "/local"
  redirect "/old" -> local
  notfound
component App:
  state dest = "/local"
  action setDest(value: string):
    dest = value
  state part = "one"
  action change:
    part = "two"
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      h1 top(nav).name
      button "Change" press=change
      input aria-label="Address" value=dest input=setDest
      link href=dest:
        text "Computed"
      link href="/old":
        text "Local"
`;

  for (const [label, href, prefix, shell] of [
    ['shell typo', 'typo', '/docs', true],
    ['shell query', '?bogus=1', '/docs', true],
    ['literal typo', 'typo', '/docs', false],
    ['undeclared query', '?bogus=1', '/docs', false],
    ['leading backslash', '\\\\docs?q=1#start', '/docs', false],
    ['relative at canonical page', 'docs', '/docs', false],
    ['relative at slash or index', 'docs', '/app/page/docs', false],
  ]) test(`external paths preserve local checks for ${label}`, () => {
    const source = shell ? shellSource + `      link href="${href}":
        text "Read"
` : `routes nav:
  home "/" render=build
  local "/local" render=build
  page "/app/page" render=build
  docs "/app/docs" render=build
  notfound render=build
component App:
  view:
    column:
      h1 top(nav).name
      if top(nav).name == "page":
        link href="${href}":
          text "Read"
`;
    const outcomes = [[], [prefix]].map(external_paths => {
      const manifest = {app:{id:'dev.exact.paths',name:'Paths'},web_routes:{client_shell:shell,...(external_paths.length ? {external_paths} : {})}};
      const {result,out} = build(label + external_paths.length, source, false, {'app.json':JSON.stringify(manifest)});
      const check = Bun.spawnSync([cli, 'check', 'web', join(out, '..', 'app.contract'), '--json']);
      const accepted = shell && href === '?bogus=1';
      for (const run of [check, result]) expect(run.exitCode, run.stdout.toString()).toBe(accepted ? 0 : 1);
      if (accepted) {
        const routes = JSON.parse(readFileSync(join(out, 'routes.json')));
        expect(routes.find(row => row.pattern === '/local').document).toBe('index.html');
        expect(readFileSync(join(out, 'index.html'), 'utf8')).toContain('href="/?bogus=1"');
      }
      return [check, result].map(run => {
        const messages = JSON.parse(run.stdout).findings.map(d => d.message);
        if (!accepted) expect(messages.join()).toContain(shell ? 'Unreachable link /typo' : 'Unreachable link');
        return messages;
      });
    });
    expect(outcomes[1]).toEqual(outcomes[0]);
  });

  for (const dev of [false, true]) test(`external paths leave cross-origin click policy intact (dev=${dev})`, async () => {
    const policy = dev ? 'press=change' : 'window="reuse"';
    const site = siblingSite('window-' + dev, `routes nav:
  home "/"
  local "/local"
  notfound${dev ? " render=build" : ""}
component App:
  state changed = false
  action change:
    changed = true
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=top(nav).id.toString() navigate=follow:
      h1 top(nav).name
      link href="https://other.example/docs" ${policy}:
        text "Other"
      link href="/docs" ${policy}:
        text "Sibling"
`, {client_shell: !dev}, dev);
    await site(async (page, url) => {
      await page.goto(url.href);
      // Observe the handler's decision before allowing a popup or leaving the test server.
      const cancelled = await page.evaluate(dev => Array.from(document.links, a => {
        let cancelled;
        (dev ? a : document).addEventListener('click', event => {
          cancelled = event.defaultPrevented;
          event.preventDefault();
        }, {once:true});
        a.click();
        return cancelled;
      }), dev);
      expect(cancelled).toEqual([true, false]);
    });
  });

  for (const deferred of [true, false]) test(`external paths skip activation and prefetch on sibling presses (deferred=${deferred})`, async () => {
    const file = deferred ? 'fixtures/storefront/app.contract' : 'routes/cold-visit.contract';
    const local = deferred ? 'Order Direct' : 'Detail';
    const target = deferred ? '/order' : '/detail';
    const source = readFileSync(join(import.meta.dir, '..', file), 'utf8')
      .replace('component ColdVisit:', '  notfound render=build\ncomponent ColdVisit:')
      .replace(/^( +)link href="\/(order|detail)"/m, '$1link href="/docs/intro":\n$1  text "Sibling"\n$&');
    const site = siblingSite('deferred-' + deferred, source);
    await site(async (page, url) => {
      const errors = [], requests = [];
      page.on('pageerror', error => errors.push(error.message));
      page.on('request', request => requests.push(new URL(request.url()).pathname));
      const ready = async () => {
        if (!deferred) await page.evaluate('import(regionPress).then(() => {})');
        expect(errors).toEqual([]);
        requests.length = 0;
      };
      if (deferred) {
        await page.goto(url.origin + '/order');
        await page.getByRole('link', {name:'Sibling'}).press('Enter', {timeout:3000});
        await page.waitForURL(url.origin + '/docs/intro', {timeout:3000});
        expect(await page.evaluate(() => sessionStorage.boot)).toBeUndefined();
      }
      await page.goto(url.href);
      await ready();
      await page.getByText('Sibling', {exact:true}).click();
      expect(page.url()).toBe(url.origin + '/docs/intro');
      expect(requests).toEqual(['/docs/intro']);
      await page.goBack();
      await ready();
      await page.getByText(local, {exact:true}).click();
      await page.getByTestId(deferred ? 'order-page' : 'update').waitFor();
      expect(new URL(page.url()).pathname).toBe(target);
      expect(requests.some(path => path.startsWith('/regions/'))).toBe(true);
      expect(requests).not.toContain(target);
      expect(errors).toEqual([]);
    });
  });

  test('external paths leave literal and changing links to the browser', async () => {
    const source = shellSource + `      link href="/docs?from=home#start" press=change:
        text "Literal"
      link href=\`/docs/\${part}?from=app#next\`:
        text "Changing"
`;
    const site = siblingSite('siblings', source, {client_shell:true});
    await site(async (page, url) => {
      const requests = [];
      page.on('request', request => {
        if (request.resourceType() === 'document') requests.push(new URL(request.url()).pathname);
      });
      for (const [name, path] of [['Literal','/docs?from=home#start'], ['Changing','/docs/two?from=app#next']]) {
        await page.goto(url.href);
        if (name === 'Changing') await page.getByText('Change', {exact:true}).click();
        await page.getByText(name, {exact:true}).click();
        expect(page.url()).toBe(url.origin + path);
        expect(await page.locator('h1').innerText()).toBe('Sibling');
      }
      await page.goto(url.href);
      await page.getByText('Local').click();
      expect(await page.locator('h1').innerText()).toBe('local');
      expect(new URL(page.url()).pathname).toBe('/local');
      expect(requests).toEqual(['/','/docs','/','/docs/two','/']);
      for (const [raw, href] of [['/docs/.. #start','/#start'], ['/docs #start','/docs#start'], ['/docs/x:/../../typo','/typo']]) {
        await page.goto(url.href);
        await page.getByLabel('Address').fill(raw);
        const link = page.getByRole('link', {name:'Computed'});
        expect(await link.getAttribute('href')).toBe(href);
        await link.click();
        expect(page.url()).toBe(url.origin + href);
        expect(requests.at(-1)).toBe('/');
      }
      const missing = await page.goto(url.origin + '/unknown');
      expect(missing.status()).toBe(404);
      expect(await page.locator('h1').innerText()).toBe('notfound');
    });
  });
}
