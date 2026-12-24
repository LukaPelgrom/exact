import {expect, test} from 'bun:test';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';

function exercise(fixture, run) {
  return exerciseSource(readFileSync(new URL(`./routes/${fixture}.contract`, import.meta.url)), [[], ['--dev']], run);
}

const edits = {name:'Edits', app:{id:'dev.exact.edits', name:'Edits'}};

async function exerciseSource(source, builds, run, manifest = edits) {
  const dir = mkdtempSync(join(tmpdir(), 'exact-routed-edit-'));
  let browser;
  try {
    const app = join(dir, 'app');
    mkdirSync(app);
    writeFileSync(join(app, 'app.contract'), source);
    writeFileSync(join(app, 'app.json'), JSON.stringify(manifest));
    browser = await suiteBrowser();
    for (const flags of builds) {
      const out = join(dir, flags.length ? 'development' : 'release');
      const built = Bun.spawnSync([webPublisher(process.env.EXACT_WEB_PUBLISHER), '--static-web', 'build', app, ...flags, '--out', out, '--json']);
      expect(built.exitCode, built.stdout.toString() + built.stderr.toString()).toBe(0);
      const page = await browser.newPage();
      try {
        page.setDefaultTimeout(5000);
        const serve = route => {
          const path = new URL(route.request().url()).pathname;
          return route.fulfill({path:join(out, path === '/' ? 'index.html' : path)});
        };
        await page.route('https://app.test/**', serve);
        const errors = [];
        page.on('pageerror', error => errors.push(error.message));
        await run(page, {
          serve,
          file: pathToFileURL(join(out, 'index.html')).href,
          click: name => page.getByRole('button', {name, exact:true}).click(),
          show: text => page.getByText(text, {exact:true}).waitFor(),
          edit: name => page.getByRole('textbox', {name, exact:true}),
        });
        expect(errors).toEqual([]);
      } finally {
        await page.close();
      }
    }
  } finally {
    await browser?.close();
    rmSync(dir, {recursive:true, force:true});
  }
}

test('a button moves a keyed stack without a navigate handler and Back restores input', async () => {
  const source = `routes nav:
  home "/" render=build
  about "/about" render=build
  notfound render=build
component App:
  state count = 0
  action add:
    count = count + 1
  action open:
    nav = go(nav, "/about")
  view:
    main navigationKey=top(nav).id.toString():
      for visit in stack(nav) key=visit.id:
        column navigationKey=visit.id.toString() testId=visit.name:
          if visit.name == "home":
            button press=add:
              text \`Count \${count}\`
            button "Open" press=open
          else:
            text "About"
`;
  await exerciseSource(source, [[], ['--dev']], async (page, {click, show}) => {
    await page.goto('https://app.test/');
    await click('Count 0');
    await click('Open');
    await page.waitForURL('https://app.test/about');
    await show('About');
    const home = page.getByTestId('home');
    expect(await home.evaluate(node => node.inert)).toBe(true);
    expect(await home.isVisible()).toBe(false);
    await page.goBack();
    await page.waitForURL('https://app.test/');
    await click('Count 1');
    await show('Count 2');
  });
}, 20000);

test('the text event opening a release session reaches its reader once', async () => {
  const source = `routes nav:
  tab home "/"
  tab second "/two"
component App:
  state draft = ""
  state edits = 0
  state saves = 0
  action edit(s: string):
    draft = s
    edits = edits + 1
  action save(s: string):
    draft = s
    saves = saves + 1
  view:
    column:
      input value=draft input=edit aria-label="Live"
      input value=draft change=save aria-label="Commit"
      input value=draft input=edit change=save aria-label="Both"
      text \`\${edits} \${saves}:\${draft}\` testId="result"
${'      text `Row ${edits}`\n'.repeat(200)}`;
  await exerciseSource(source, [[]], async (page, {edit}) => {
    const fire = (name, type) => edit(name).evaluate((field, type) => {
      Object.defineProperty(field, '_waking', {value:'other'});
      field.value = 'Oslo';
      field.dispatchEvent(new Event(type, {bubbles:true}));
    }, type);
    const result = () => page.getByTestId('result').textContent();
    await page.goto('https://app.test/');
    await fire('Live', 'input');
    expect(await result()).toBe('1 0:Oslo');
    await page.reload();
    await fire('Commit', 'change');
    expect(await result()).toBe('0 1:Oslo');
    await page.reload();
    await fire('Both', 'input');
    expect(await result()).toBe('1 0:Oslo');
    await fire('Both', 'change');
    expect(await result()).toBe('1 1:Oslo');
    await page.reload();
    await edit('Live').evaluate(field => {
      field.value = field.defaultValue;
      field.dispatchEvent(new Event('input', {bubbles:true}));
    });
    expect(await result()).toBe('1 0:');
    await page.reload();
    await edit('Live').focus();
    await fire('Live', 'input');
    expect(await result()).toBe('1 0:Oslo');
  });
}, 45000);

test('a first checkbox click reaches the reader once before or after the shared script loads', async () => {
  // Four routes share a script large enough to load with defer.
  const source = `routes nav:
  tab home "/"
  tab second "/two"
  tab third "/three"
  tab fourth "/four"
component App:
  state on = false
  state edits = 0
  state presses = 0
  action setOn(v: bool):
    on = v
    edits = edits + 1
  action count:
    presses = presses + 1
  view:
    column:
      input type="checkbox" checked=on input=setOn aria-label="Check"
      input type="checkbox" switch checked=on change=setOn press=count aria-label="Switch"
      text \`\${on} \${edits} \${presses}\` testId="result"
${'      text `Row ${edits}`\n'.repeat(450)}`;
  await exerciseSource(source, [[]], async (page, {serve}) => {
    const held = Promise.withResolvers();
    await page.route('https://app.test/regions/*.js', async route => {
      await held.promise;
      await serve(route);
    });
    try {
      await page.goto('https://app.test/', {waitUntil:'commit'});
      await page.waitForFunction(() => document.readyState !== 'loading');
      expect(await page.locator('script[defer]').count()).toBe(1);
      await page.getByRole('checkbox').click();
    } finally {
      held.resolve();
    }
    await page.waitForLoadState('load');
    expect(await page.getByTestId('result').textContent()).toBe('true 1 0');
    expect(await page.getByRole('checkbox').isChecked()).toBe(true);

    // A click without a pointer or focus event wakes the session during dispatch.
    await page.goto('about:blank');
    await page.goto('https://app.test/');
    await page.getByRole('switch').evaluate(n => n.click());
    expect(await page.getByTestId('result').textContent()).toBe('true 1 1');
    expect(await page.getByRole('switch').isChecked()).toBe(true);
  });
}, 45000);

test('each mounted route supplies its captured ID and the edited value to a mutation', () =>
  exercise('captured-input-mutation', async page => {
    await page.route('https://tabs.example/**', route => route.fulfill({json:route.request().postDataJSON()}));
    await page.goto('https://app.test/');
    for (const [id, title] of [['a', 'First'], ['b', 'Second']]) {
      await page.getByRole('button', {name:'Product ' + id.toUpperCase()}).click();
      const [request] = await Promise.all([
        page.waitForRequest(req => req.method() === 'PATCH'),
        page.getByRole('textbox', {name:'Rename'}).fill(title),
      ]);
      expect(new URL(request.url()).pathname).toBe('/products/' + id);
      expect(request.postDataJSON()).toEqual({id, title});
      expect(await page.getByTestId('last').textContent()).toBe(id + ':' + title);
    }
  }), 45000);

test('two fixed child reads belong to each visit, including a second visit to the same URL', () =>
  exercise('visits', async (page, {click, show}) => {
    const log = [], held = [];
    await page.route('https://notes.example/**', route => {
      const id = Number(route.request().url().split('/').pop());
      log.push(id);
      const version = log.filter(item => item === id).length;
      const deliver = () => route.fulfill({json:{id, title:`Record ${id}-${version}`}});
      if (version === 3) held.push(deliver);
      else return deliver();
    });
    async function check(id, version = 1) {
      await show(`Record ${id}-${version}`);
      await show(`Record ${id + 10}-${version}`);
    }
    await page.goto('https://app.test/');
    await click('Open');
    await check(1);
    await click('Next');
    await check(2);
    await click('Next');
    await check(1, 2);
    await click('Back');
    await check(2);
    const requests = [1, 11].map(id => page.waitForRequest('https://notes.example/notes/' + id));
    await click('Next');
    await Promise.all(requests);
    await click('Back');
    await check(2);
    expect(held).toHaveLength(2);
    for (const deliver of held.reverse()) await deliver();
    await click('Back');
    await check(1);
    expect(log.sort((a,b) => a-b)).toEqual([1,1,1,2,11,11,11,12]);
  }), 45000);

test('an unresolved save outlives an editor without replaying an append or replacing a draft', () =>
  exercise('settings', async (page, {click, edit, show}) => {
    const writes = [], checks = [], reads = [];
    const rows = [null, {id:1,revision:1,summary:'A'}, {id:2,revision:1,summary:'B'}];
    const ledger = new Map();
    function decide({id, operation, base, field, value}) {
      if (!ledger.has(operation)) {
        const row = rows[id];
        const accept = row.revision === base;
        if (accept) {
          row.revision++;
          row.summary = field + '=' + value;
        }
        ledger.set(operation, {id, operation, decision:accept ? 'committed' : 'rejected', revision:row.revision});
      }
      return ledger.get(operation);
    }

    let release, delayedRead;
    await page.route('https://settings.example/**', route => {
      const request = route.request();
      const path = new URL(request.url()).pathname;
      if (path.startsWith('/read/')) {
        const id = Number(path.split('/').pop());
        reads.push(id);
        if (reads.length === 3) {
          delayedRead = () => route.fulfill({json:{id, revision:1, summary:'stale'}});
          return;
        }
        return route.fulfill({json:rows[id]});
      }
      const data = request.postDataJSON();
      if (path === '/append') {
        writes.push(data);
        if (data.operation === 1) {
          decide(data);
          release = () => route.abort('failed');
          return;
        }
        if (data.operation === 3) return route.abort('failed');
        return route.fulfill({json:decide(data)});
      }
      checks.push(data);
      if (checks.length === 1) return route.fulfill({json:{...ledger.get(1), operation:99}});
      const receipt = decide(data);
      if (checks.length === 3) return route.abort('failed');
      return route.fulfill({json:receipt});
    });
    await page.goto('https://app.test/');
    await click('Edit A');
    await show('Loaded 1 A');
    await edit('Name').fill('Alice');
    await click('Save name');
    await show('Sending 1 name');
    await click('Back');
    await click('Edit B');
    await show('Loaded 1 B');
    await edit('City').fill('Oslo');
    expect(await page.getByRole('button', {name:'Save city'}).count()).toBe(0);
    await release();
    await show('Unknown 1 name');
    await click('Resolve');
    await show('Unknown 1 name');
    await click('Resolve');
    await show('Saved 1 name');
    expect(await edit('City').inputValue()).toBe('Oslo');
    await click('Save city');
    await show('Saved 2 city');
    const asked = page.waitForRequest('https://settings.example/read/2');
    await click('Reload');
    await asked;
    await click('Reload');
    await show('Loaded 2 city=Oslo');
    await delayedRead();
    await edit('Unit').fill('kg');
    await click('Save unit');
    await show('Unknown 2 unit');
    await click('Resolve');
    await show('Unknown 2 unit');
    await click('Resolve');
    await show('Rejected 2 unit');
    expect(decide(writes[2]).decision).toBe('rejected');
    await edit('Goal').fill('10');
    await click('Save goal');
    await show('Saved 2 goal');
    expect(rows[2].revision).toBe(3);
    expect(reads).toEqual([1,2,2,2]);
    expect(writes.map(w => [w.id,w.operation,w.base,w.field,w.value])).toEqual([
      [1,1,1,'name','Alice'], [2,2,1,'city','Oslo'], [2,3,2,'unit','kg'], [2,4,2,'goal','10'],
    ]);
    expect(checks).toEqual([{id:1,operation:1},{id:1,operation:1},{id:2,operation:3},{id:2,operation:3}]);
  }), 45000);

test('two editors cannot both append against the same revision', () =>
  exercise('settings', async (page, {click, show, edit, serve}) => {
    const peer = await page.context().newPage();
    peer.setDefaultTimeout(5000);
    try {
      await peer.route('https://app.test/**', serve);
      const row = {id:1, revision:1, summary:'A'};
      const writes = [];
      let deliver;
      for (const editor of [page, peer]) {
        // Each connection has an independent operation namespace. Both edit the same row.
        await editor.route('https://settings.example/**', route => {
          const request = route.request();
          if (request.method() === 'GET') return route.fulfill({json:row});
          const {id, operation, base, value} = request.postDataJSON();
          writes.push({id, operation, base, value});
          const apply = () => {
            const accepted = base === row.revision;
            if (accepted) {
              row.summary = value;
              row.revision++;
            }
            return route.fulfill({json:{
              id, operation, revision:row.revision, decision:accepted ? 'committed' : 'rejected',
            }});
          };
          if (editor === page) deliver = apply;
          else return apply();
        });
        await editor.goto('https://app.test/');
        await editor.getByRole('button', {name:'Edit A'}).click();
        await editor.getByText('Loaded 1 A').waitFor();
      }
      await edit('Name').fill('Older');
      await Promise.all([page.waitForRequest('https://settings.example/append'), click('Save name')]);
      await peer.getByRole('textbox', {name:'Name'}).fill('Newer');
      await peer.getByRole('button', {name:'Save name'}).click();
      await peer.getByText('Saved 1 name').waitFor();
      await deliver();
      await show('Rejected 1 name');
      expect(await page.getByRole('button', {name:'Save name'}).count()).toBe(0);
      await click('Reload');
      await show('Loaded 2 Newer');
      expect(await edit('Name').inputValue()).toBe('Older');
      expect(writes).toEqual([
        {id:1, operation:1, base:1, value:'Older'},
        {id:1, operation:1, base:1, value:'Newer'},
      ]);
    } finally {
      await peer.close();
    }
  }), 45000);

// These are the producer's expected runs. Preserve spaces before each tab.
const vectors = (await Bun.file(new URL('../../markdown/tests/replies.tsv', import.meta.url)).text())
  .trimEnd().split('\n').map(line => line.split('\t').slice(1).map(field => {
    const cut = field.indexOf(':');
    const style = field.slice(0, cut);
    return {text:field.slice(cut + 1), strong:style === 'strong', code:style === 'code'};
  }));

test('history commits contiguous pages, bounds retention and restarts only by explicit snapshot', () =>
  exercise('replies', async (page, {click, show}) => {
    const entry = (seq, runs = vectors[1]) => ({seq, subject:'Build', runs});
    const endpoint = 'https://history.example/page';
    let answer, release;
    // Split the response the host reads inside a UTF-8 code point.
    await page.addInitScript(url => {
      const fetch = window.fetch;
      window.fetch = async (...args) => {
        const response = await fetch(...args);
        if (args[0] !== url || window.splitAt) return response;
        const bytes = new Uint8Array(await response.arrayBuffer());
        window.splitAt = bytes.indexOf(0xc3) + 1;
        return new Response(new ReadableStream({
          start(c) {
            c.enqueue(bytes.slice(0, window.splitAt));
            c.enqueue(bytes.slice(window.splitAt));
            c.close();
          },
        }), {headers:response.headers});
      };
    }, endpoint);
    const requests = [];
    await page.route(endpoint, route => {
      const data = route.request().postDataJSON();
      requests.push(data);
      if (answer === null) {
        release = () => route.fulfill({json:{...data, entries:[entry(2)], more:false, expired:false, current:data.feed}});
        return;
      }
      if (answer === 'drop') return route.abort('failed');
      return route.fulfill({json:{...data, more:false, expired:false, current:data.feed, ...answer}});
    });
    await page.goto('https://app.test/');
    async function load(button, response, status) {
      answer = response;
      const [request] = await Promise.all([page.waitForRequest(endpoint), click(button)]);
      await show(status);
      return request.postDataJSON();
    }
    const row = seq => page.getByTestId('entry-' + seq);
    const entries = Array.from({length:8}, (_, i) => entry(i + 1, vectors[i]));
    expect(await load('Refresh', {entries, more:true}, 'Loaded')).toEqual({feed:'first',after:0,snapshot:false});
    await show('Feed first at 8');
    expect(await page.evaluate(() => window.splitAt)).toBeGreaterThan(0);
    expect(await row(1).textContent()).toBe('BuildReady for café');
    expect(await row(2).textContent()).toBe('BuildChanged 🐚');
    expect(await row(3).textContent()).toBe('Build<b>literal</b>');
    expect(await row(4).textContent()).toBe('Build[link](https://example.org)');
    expect(await page.locator('a, b').count()).toBe(0);
    expect(await row(1).getByText('Ready').evaluate(el => getComputedStyle(el).fontWeight)).toBe('700');
    expect(await row(1).getByText('café').evaluate(el => getComputedStyle(el).fontFamily)).toContain('monospace');
    expect(await load('More', {entries:[entry(9)]}, 'Loaded')).toEqual({feed:'first',after:8,snapshot:false});
    await show('Feed first at 9');
    expect(await row(1).count()).toBe(0);
    expect(await row(2).count()).toBe(1);
    await load('Refresh', {entries:[]}, 'Up to date');
    for (const bad of [
      {entries:[entry(9)]}, {entries:[entry(11)]}, {entries:[entry(10),entry(10)]},
      {entries:[entry(10.5)]}, {entries:[],more:true}, {entries:[entry(10)],after:8},
      {entries:[entry(10)],current:'second'}, {entries:[entry(10,[])]},
      {entries:[entry(10,Array(33).fill(vectors[0][0]))]},
      {entries:[entry(10,[{...vectors[0][0],text:'x'.repeat(2049)}])]},
      {entries:Array.from({length:9}, (_,i) => entry(i + 10))},
    ]) {
      expect((await load('Refresh', bad, 'Invalid page')).after).toBe(9);
      expect(await row(10).count()).toBe(0);
    }
    await load('Refresh', {entries:[{seq:10}]}, 'Read failed');
    await load('Refresh', 'drop', 'Read failed');
    await load('Refresh', {entries:[], expired:true}, 'History expired');
    await load('Snapshot', {entries:[entry(1)]}, 'Invalid page');
    await show('Feed first at 9');
    expect(await row(9).count()).toBe(1);
    expect(await load('Snapshot', {entries:[entry(1)], current:'second'}, 'Loaded'))
      .toEqual({feed:'first',after:9,snapshot:true});
    await show('History replaced');
    await show('Feed second at 1');
    expect(await row(9).count()).toBe(0);
    answer = null;
    await Promise.all([page.waitForRequest(endpoint), click('Refresh')]);
    await show('Loading');
    expect(requests.at(-1)).toEqual({feed:'second',after:1,snapshot:false});
    await page.reload();
    await show('Feed first at 0');
    await release();
    expect(await row(2).count()).toBe(0);
  }), 45000);

test('a mounted counter survives a render that does not read it', () =>
  exercise('conditional-counter', async (page, {click}) => {
    await page.goto('https://app.test/');
    const value = page.getByTestId('value');
    expect(await value.textContent()).toBe('0');
    await click('Add');
    expect(await value.textContent()).toBe('1');
    await click('Step');
    expect(await value.textContent()).toBe('hidden');
    await click('Step');
    expect(await value.textContent()).toBe('1');
  }), 45000);

const saveSource = `source save(title: string) -> bool:
  url "https://save.example/write"
  header "X-Title" "{title}"
`;

const invalidSave = (mode = 'newest') => `${saveSource}
component App:
  state handled = 0
  mutation saved as shape bool${mode === 'parallel' ? ' parallel' : ''}
    on failed(e):
      saved = none
      handled = handled + 1
  action save:
    send saved = save("a\\nb")
  action hold:
    send saved = save("title")
  view:
    column:
      button "Save" press=save
      button "Hold" press=hold testId="hold"
      text \`\${failed(saved)} / \${handled}\` testId="status"
`;

test('two invalid sends each run a failure handler after the sending turn', async () => {
  await exerciseSource(invalidSave(), [[], ['--dev']], async (page, {show}) => {
    const sent = [];
    await page.route('https://save.example/**', route => {
      sent.push(route.request().url());
      return route.abort();
    });
    await page.goto('https://app.test/');
    expect(await page.evaluate(() => {
      document.querySelector('button').click();
      document.querySelector('button').click();
      return document.querySelector('[data-testid=status]').textContent;
    })).toBe('true / 0');
    await show('false / 2');
    expect(sent).toEqual([]);
  });
}, 30000);

for (const mode of ['newest', 'parallel']) {
  test(`${mode} refuses the 65th outstanding send until failure handlers run`, async () => {
    await exerciseSource(invalidSave(mode), [['--dev']], async page => {
      await page.route('https://save.example/**', route => route.abort());
      await page.goto('https://app.test/');
      const active = mode === 'parallel' ? 1 : 0;
      expect(await page.evaluate(active => {
        const {exact} = document.body;
        exact.deferLanding = true;
        if (active) document.querySelector('[data-testid=hold]').click();
        const save = () => document.querySelector('button').click();
        for (let i = active; i < 64; i++) save();
        const full = exact.verdict;
        save();
        const overflow = exact.verdict;
        exact.land();
        const drained = document.querySelector('[data-testid=status]').textContent;
        save();
        return [full, overflow, drained, exact.verdict];
      }, active)).toEqual(['Accepted', 'CommitRefused', `false / ${64 - active}`, 'Accepted']);
    });
  }, 30000);
}

test('a detached root cannot run a queued failure handler', async () => {
  await exerciseSource(invalidSave(), [['--dev']], async page => {
    await page.goto('https://app.test/');
    expect(await page.evaluate(() => {
      const root = document.body;
      root.exact.deferLanding = true;
      root.querySelector('button').click();
      root.remove();
      root.exact.land();
      return root.querySelector('[data-testid=status]').textContent;
    })).toBe('true / 0');
  });
}, 30000);

test('a new login discards queued failures from the previous login', async () => {
  const manifest = JSON.parse(readFileSync(new URL('./auth-cookie/app.json', import.meta.url)));
  const source = 'type Account = { state: string, subject: string, error: string }\n' +
    invalidSave().replace('  state handled', '  resource account = exactAccount() as shape Account\n  state handled') +
    '      text account.subject\n';
  await exerciseSource(source, [['--dev']], async (page, {show}) => {
    let login = 0;
    await page.route('https://app.test/auth/session', route => route.fulfill({
      json:{state:'signed-in', subject:'reader' + ++login, error:''},
      headers:{'Cache-Control':'no-store', 'Exact-Login':'a'.repeat(22) + login},
    }));
    await page.goto('https://app.test/');
    await show('reader1');
    expect(await page.evaluate(() => {
      document.querySelector('button').click();
      const queued = document.querySelector('[data-testid=status]').textContent;
      dispatchEvent(new PageTransitionEvent('pagehide', {persisted:true}));
      dispatchEvent(new PageTransitionEvent('pageshow', {persisted:true}));
      document.querySelector('button').click();
      const {exact} = document.body;
      const held = exact.verdict;
      exact.land();
      return [queued, held, document.querySelector('[data-testid=status]').textContent];
    })).toEqual(['true / 0', 'CommitRefused', 'false / 0']);
    await show('reader2');
    expect(await page.evaluate(() => {
      document.querySelector('button').click();
      document.body.exact.land();
      return document.querySelector('[data-testid=status]').textContent;
    })).toBe('false / 1');
  }, manifest);
}, 30000);

test('a missing serving origin queues a refusal for the send', async () => {
  const save = `  state reason = ""
  mutation saved as shape bool
    on failed(e):
      reason = e.code + " / " + e.message
  action save:
    send saved = save()`;
  const controls = `      button "Save" press=save
      text \`\${failed(saved)} / \${reason}\` testId="status"`;
  const check = async (page, {file}) => {
    await page.goto(file);
    expect(await page.evaluate(() => {
      document.querySelector('button').click();
      return document.querySelector('[data-testid=status]').textContent;
    })).toBe('true / ');
    await page.getByText('true / refused / save: This source needs a serving HTTP(S) origin.').waitFor();
  };
  await exerciseSource(`source save() -> bool:
  origin serving
  url "/write"
  method "POST"

component App:
${save}
  view:
    column:
${controls}
`, [[], ['--dev']], check);

  // The home document shares its early read's formatter with the send. The file URL
  // opens the fallback route, where the read stays gated and only the button uses it.
  await exerciseSource(`routes nav:
  home "/" render=client
  notfound render=build

source save() -> bool:
  origin serving
  url "/write"

component App:
  resource initial = save() when top(nav).name == "home" as shape bool
${save}
  action follow(url: string):
    nav = replace(nav, url)
  view:
    column navigationKey=top(nav).id.toString() navigate=follow:
      text top(nav).url
      text \`Read \${initial}\`
${controls}
`, [['--dev']], async (page, helpers) => {
    expect(readFileSync(new URL(helpers.file), 'utf8').includes('data-exact-route-requests')).toBe(true);
    await check(page, helpers);
  });
}, 30000);

test('a cycle of failed preparations stops at the engine fire limit', async () => {
  // The extra firing lets an unbounded implementation finish the test.
  const source = `${saveSource}
component App:
  state fires = 0
  mutation first as shape bool
    on failed(e):
      if fires < 4096:
        send second = save("a\\nb")
      fires = fires + 1
  mutation second as shape bool
    on failed(e):
      send first = save("a\\nb")
      fires = fires + 1
  action start:
    send first = save("a\\nb")
  view:
    column:
      button "Start" press=start
      text fires.toString() testId="fires"
`;
  await exerciseSource(source, [['--dev']], async page => {
    await page.goto('https://app.test/');
    expect(await page.evaluate(() => {
      const {exact} = document.body;
      const fires = () => document.querySelector('[data-testid=fires]').textContent;
      exact.deferLanding = true;
      document.querySelector('button').click();
      return [exact.land(), fires(), exact.land(), fires(), exact.work.length];
    })).toEqual(['CommitRefused', '4096', 'Accepted', '4097', 0]);
  });
}, 30000);

test('a send leaves the action reading its starting status until settlement', async () => {
  const source = `${saveSource}
component App:
  state seen = ""
  mutation saved as shape bool
    on failed(e):
      seen = e.code
  action submit(title: string):
    send saved = save(title)
    let code = match failure(saved) { case some(f) => f.code, case none => "-" }
    seen = \`\${failed(saved)} \${pending(saved)} \${code}\`
  view:
    column:
      button "Invalid" press=submit("a\\nb")
      button "Retry" press=submit("title")
      text \`\${seen} / \${failed(saved)} \${pending(saved)}\` testId="status"
`;
  await exerciseSource(source, [[], ['--dev']], async page => {
    await page.route('https://save.example/**', route => route.abort());
    await page.goto('https://app.test/');
    expect(await page.evaluate(() => {
      const [invalid, retry] = document.querySelectorAll('button');
      return [invalid, retry, invalid].map(button => {
        button.click();
        return document.querySelector('[data-testid=status]').textContent;
      });
    })).toEqual(['false false - / true false', 'true false error / false true', 'false true - / true false']);
  });
}, 30000);

test('a failure handler can replace the argument of a pending read', async () => {
  const source = `${saveSource}
source detail(id: string) -> string:
  url "https://save.example/detail/{id}"
  header "X-Mode" "detail"

component App:
  state selectedId = "one"
  resource item = detail(selectedId) as shape string
  mutation saved as shape bool
    on failed(e):
      selectedId = "two"
  action submit:
    send saved = save("a\\nb")
  view:
    column:
      button "Save" press=submit
      text \`\${selectedId} / \${item}\` testId="detail"
`;
  await exerciseSource(source, [['--dev']], async page => {
    await page.route('https://save.example/**', () => {});
    await page.goto('https://app.test/');
    expect(await page.evaluate(() => {
      const {exact} = document.body;
      document.querySelector('button').click();
      exact.land();
      const reply = (cap, value) => exact.deliver(cap, {status:200, body:JSON.stringify(value), headers:[]});
      const stale = reply(exact.capabilities[0], 'old');
      if (exact.capabilities[1]) reply(exact.capabilities[1], 'new');
      return [exact.work.map(r => new URL(r.url).pathname), stale, document.querySelector('[data-testid=detail]').textContent];
    })).toEqual([['/detail/one', '/detail/two'], 'Cancelled', 'two / new']);
  });
}, 30000);

test('a split route refuses non-finite arithmetic in a failure handler', async () => {
  // The second handler marks the end of the first attempt and makes the retry finite.
  const source = `routes nav:
  home "/" render=build
  profile "/profile" render=build
${saveSource}
component App:
  state total = 4
  state count = 0
  state average = 1
  mutation saved as shape bool
    on failed(e):
      saved = none
      average = total / count
  mutation marker as shape bool
    on failed(e):
      count = 2
  action submit:
    send saved = save("a\\nb")
    send marker = save("a\\nb")
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=top(nav).id.toString() navigate=follow:
      link "Profile" href="/profile"
      if top(nav).name == "home":
        button "Save" press=submit
        text \`\${failed(saved)} / \${average}\` testId="status"
        text \`Count \${count}\`
      if top(nav).name == "profile":
        text "${'x'.repeat(1250)}"
`;
  await exerciseSource(source, [[]], async (page, {click, show}) => {
    await page.goto('https://app.test/');
    await click('Save');
    await show('Count 2');
    expect(await page.getByTestId('status').textContent()).toBe('true / 1');
    await click('Save');
    await show('false / 2');
  });
}, 30000);
