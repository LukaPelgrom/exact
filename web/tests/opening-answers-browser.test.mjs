// A page that arrives with the answers to its opening requests (LLP 1153.005), read in a browser.
import assert from 'node:assert/strict';
import {afterAll, beforeAll, test} from 'bun:test';
import {cpSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync} from 'node:fs';
import {createServer} from 'node:http';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {openingAnswers} from '../serve/opening-answers.mjs';
import {serveStatic} from '../serve/serve.mjs';
import {staticPublication} from '../serve/static-publication.mjs';
import {withPublicationHost} from './route-loading/publication-host.mjs';
import {webPublisher} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..'), fixture = join(import.meta.dir, 'opening-answers');
const engines = (process.env.EXACT_OPENING_ANSWERS_ENGINES ?? 'chromium').split(',');
const listen = async handler => {
  const server = createServer(handler);
  await new Promise(done => server.listen(0, '127.0.0.1', done));
  return {server, origin: 'http://127.0.0.1:' + server.address().port};
};
// A browser says how it asks (Sec-Fetch-Mode); the server that makes the page does not.
let work, api, sites = {}, site, asked = [], sent = [], refuseServer = false, wave = 1;
const same = html => html;
// What a case and a seed change in a page that carries answers.
let edit = same, seed = same;
// Holds the end of a page back from the middle of its first answer, until it settles.
let held = null;

beforeAll(async () => {
  work = realpathSync(mkdtempSync(join(tmpdir(), 'exact-opening-answers-')));
  api = await listen((request, response) => {
    const by = request.headers['sec-fetch-mode'] ? 'browser' : 'server';
    asked.push(by + ' ' + request.url);
    if (by === 'server' && refuseServer) return void response.writeHead(503).end();
    const value = decodeURIComponent(request.url.slice(1)) + '#' + wave;
    response.writeHead(200, {'content-type': 'application/json', 'access-control-allow-origin': '*'}).end(JSON.stringify({value}));
  });
  const contract = readFileSync(join(fixture, 'app.contract'), 'utf8').replaceAll('https://answers.example', api.origin);
  // Without the request that needs the address, the opening script and the session are one script.
  const constant = contract.split('\n').filter(line => !/\bone\b.*(?:item\(|\.value)/.test(line)).join('\n');
  sites = {ordinary: await publish('ordinary', contract), joined: await publish('joined', constant)};
}, 600000);
afterAll(() => {
  api?.server.close();
  for (const {server} of Object.values(sites)) server.close();
  if (work) rmSync(work, {recursive: true, force: true});
});

// Publishes a page that carries its answers, and serves it as a case has it changed.
async function publish(name, contract) {
  const app = join(work, name), out = app + '-site';
  mkdirSync(app);
  cpSync(join(fixture, 'app.json'), join(app, 'app.json'));
  writeFileSync(join(app, 'app.contract'), contract);
  const build = Bun.spawnSync([webPublisher(process.env.EXACT_WEB_PUBLISHER), '--static-web', 'build', app, '--out', out, '--json'],
    {cwd: root, stdout: 'pipe', stderr: 'pipe'});
  assert.equal(build.exitCode, 0, build.stdout.toString() + build.stderr.toString());
  writeFileSync(out + '.json', build.stdout);
  const publication = staticPublication(out);
  let answers;
  const served = await listen((request, response) => {
    response.on('finish', () => sent.push(response.statusCode));
    if (held) {
      const end = response.end.bind(response);
      response.end = body => {
        const at = body.indexOf('<!--exact-answer') + 20;
        response.write(body.subarray(0, at));
        held.then(() => end(body.subarray(at)));
      };
    }
    serveStatic(out, request, response, null, null, publication, async (request, found) => {
      const made = await answers(request, found);
      return made && {...made, body: Buffer.from(edit(seed(made.body.toString())))};
    }).catch(error => response.destroy(error));
  });
  answers = openingAnswers(served.origin);
  return {...served, out};
}

async function visit(engine, check, name = 'ordinary') {
  site = sites[name];
  const context = await (await suiteBrowser(engine)).newContext();
  asked = [];
  sent = [];
  refuseServer = false;
  wave = 1;
  edit = seed = same;
  held = null;
  try {
    const page = await context.newPage(), errors = [];
    page.on('pageerror', error => errors.push(String(error)));
    const reads = (id, text) => page.waitForFunction(([id, text]) =>
      document.querySelector(`[data-testid="${id}"]`)?.textContent === text, [id, text], {timeout: 5000});
    await check(page, reads);
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
  }
}

async function answered(page, reads) {
  await page.goto(site.origin + '/items/7');
  await reads('greeting', 'greeting#1');
  await reads('item', 'item/7#1');
  assert.deepEqual(asked.toSorted(), ['server /greeting', 'server /item/7'], 'the browser asks for nothing it was sent');
  assert.equal(await page.evaluate(() => document.documentElement.childNodes.length), 2, 'the answers leave the page');
  // An answer serves its opening request alone. The same address asks again on a later visit.
  wave = 2;
  await page.locator('[data-testid="home"]').click();
  await page.waitForFunction(() => location.pathname === '/', null, {timeout: 5000});
  await page.locator('[data-testid="open"]').click();
  await reads('item', 'item/7#2');
  assert.deepEqual(asked.slice(2), ['browser /item/7']);
}

// A reload restores the session from its history entry, which the opening script leaves to it.
async function reload(page, reads) {
  await page.goto(site.origin + '/');
  await reads('greeting', 'greeting#1');
  wave = 2;
  await page.reload();
  await reads('greeting', 'greeting#2');
  assert.deepEqual(asked, ['server /greeting', 'server /greeting', 'browser /greeting']);
}

async function back(page, reads) {
  await page.addInitScript(() => {
    addEventListener('unload', () => {}); // a frozen page would not open again
    // An entry left before its session started holds nothing to restore.
    if (self.NavigationHistoryEntry) NavigationHistoryEntry.prototype.getState = () => undefined;
  });
  await page.goto(site.origin + '/');
  await reads('greeting', 'greeting#1');
  await page.goto('about:blank');
  wave = 2;
  await page.goBack();
  await reads('greeting', 'greeting#2');
  assert.equal(asked.at(-1), 'browser /greeting');
}

// A page that a service worker controls reads the worker's answers.
async function worker(page, reads) {
  await page.addInitScript(() => Object.defineProperty(navigator.serviceWorker, 'controller', {value: {}}));
  await page.goto(site.origin + '/');
  await reads('greeting', 'greeting#1');
  assert.deepEqual(asked, ['server /greeting', 'browser /greeting']);
}

async function cut(page, reads) {
  edit = html => {
    assert.match(html, /#1[^]*$/);
    return html.replace(/#1[^]*$/, '#');
  };
  await page.goto(site.origin + '/');
  await reads('greeting', 'greeting#1');
  assert.deepEqual(asked, ['server /greeting', 'browser /greeting'], 'the browser asks for the answer it never got');
}

for (const engine of engines) {
  test(engine + ' opens a page with its answer and asks again on a later visit', () => visit(engine, answered), 30000);

  test(engine + ' shows the answers of the address it opens, as text', () => visit(engine, async (page, reads) => {
    const id = '--><script>"&\u2028';
    await page.goto(site.origin + '/items/' + encodeURIComponent(id));
    await reads('item', 'item/' + id + '#1');
    assert.deepEqual(asked.toSorted(), ['server /greeting', 'server /item/' + encodeURIComponent(id)]);
  }), 30000);

  test(engine + ' asks for an answer the server could not get', () => visit(engine, async (page, reads) => {
    refuseServer = true;
    await page.goto(site.origin + '/');
    await reads('greeting', 'greeting#1');
    assert.deepEqual(asked, ['server /greeting', 'browser /greeting']);
  }), 30000);

  test(engine + ' asks for an answer a cut page lost', () => visit(engine, cut), 30000);

  test(engine + ' keeps an answer that arrives after a press', () => visit(engine, async (page, reads) => {
    let release;
    held = new Promise(done => release = done);
    await page.goto(site.origin + '/', {waitUntil: 'commit'});
    await page.locator('[data-testid="count"]').click();
    await reads('count', '1');
    release();
    await reads('greeting', 'greeting#1');
    await reads('count', '1');
    assert.deepEqual(asked, ['server /greeting']);
  }), 30000);

  test(engine + ' asks again when Back opens a stored page', () => visit(engine, back), 30000);

  test(engine + ' leaves its requests to a service worker', () => visit(engine, worker), 30000);

  test(engine + ' leaves a reload to the session', () => visit(engine, reload, 'joined'), 30000);

  test(engine + ' reuses its stored page while the answer is the same', () => visit(engine, async (page, reads) => {
    await page.goto(site.origin + '/');
    await reads('greeting', 'greeting#1');
    const revisit = async () => {
      await page.goto('about:blank');
      await page.goto(site.origin + '/');
    };
    await revisit();
    await reads('greeting', 'greeting#1');
    wave = 2;
    await revisit();
    await reads('greeting', 'greeting#2');
    assert.deepEqual(asked, Array(3).fill('server /greeting'));
    assert.deepEqual(sent, [200, 304, 200]);
  }), 30000);
}

test('the server command sends a page with its answer when asked to', async () => {
  for (const [option, answers] of [[[], 0], [['--page-data', 'http://site.example'], 1]]) {
    await withPublicationHost(sites.ordinary.out, async origin => {
      const html = await (await fetch(origin)).text();
      assert.equal(html.split('<!--exact-answer').length - 1, answers);
    }, {mode: [...option, '--publication']});
  }
}, 30000);

// Each seed breaks the opening script the server sends, and the case that names it must fail.
for (const [name, from, to, check, site] of [
  ['an answer read by the session', 'document.body.exactLaunchScript&&', '', reload, 'joined'],
  ['a stored answer shown by Back', "==='back_forward'", '===1', back],
  ['a service worker passed by', 'navigator.serviceWorker?.controller', 'false', worker],
  ['an answer left in the page', 'at.remove();', '', answered],
  ['no request for a lost answer', 'answer||globalThis.fetch(url,options)', 'answer||new Promise(()=>{})', cut],
  ['a cut answer taken for a whole one', '\\x02$/', '/', cut],
]) {
  test('the seed "' + name + '" is refused', () => visit('chromium', async (page, reads) => {
    seed = html => {
      assert.ok(html.includes(from), 'the seed finds its text');
      return html.replace(from, to);
    };
    await assert.rejects(check(page, reads), /Timeout|never got|leave the page|deepEqual|strictly/);
  }, site), 30000);
}
