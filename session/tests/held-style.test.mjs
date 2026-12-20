import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { test } from 'bun:test';
import { measureSelectionReads, boundedReads } from './support/edit-work.mjs';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { browserEnv, command, connect, passed } from '../../apps/forma-workload/tests/web-browser.mjs';

const fixture = readFileSync(new URL('./held-style.contract', import.meta.url), 'utf8');
const value = size => ['--value', String(size)];
const expect = size => ['--expect', String(size)];
const remove = ['--remove'];

async function withBrowser(body, source = fixture) {
  const app = mkdtempSync(join(tmpdir(), 'held-style-'));
  const file = join(app, 'app.contract');
  writeFileSync(file, source);
  writeFileSync(join(app, 'app.json'), '{"name":"Panes","app":{"id":"dev.exact.panes","name":"Panes"}}');
  const env = browserEnv(app);
  const run = (verb, ...args) => command(app, env, verb, 'web', ...args);
  const ok = (...args) => run(...args).then(passed);
  const read = () => readFileSync(file, 'utf8');
  const edit = (property, ...args) => run('set-style', '--property', property, ...args);
  let browser;
  try {
    await ok('open', '/');
    browser = await connect(app);
    const reconnect = async () => {
      browser.close();
      browser = await connect(app);
    };
    await body({ app, env, run, ok, read, edit, reconnect, page: (...args) => browser.page(...args) });
  } finally {
    browser?.close();
    try { await command(app, env, 'close'); }
    finally { rmSync(app, { recursive: true, force: true }); }
  }
}

const sides = ['left', 'right'];
const id = side => 'pane-' + side;
const geometry = page => page(sides => sides.map(side => {
  const find = id => document.querySelector(`[data-testid="${id}"]`);
  const pane = find('pane-' + side);
  const box = pane.getBoundingClientRect();
  const child = find(side + '-text').getBoundingClientRect();
  return [child.x - box.x, child.y - box.y, box.width, box.height];
}), sides);

async function select(ok, page, side, how) {
  const target = await page((id, how) => {
    const node = document.querySelector(`[data-testid="${id}"]`);
    const rect = node.getBoundingClientRect();
    if (how === 'point') return ['--point', [rect.right - 2, rect.bottom - 2].join(',')];
    if (how === 'node') return ['node ' + [...document.querySelectorAll('[data-site]')].indexOf(node)];
    return [id];
  }, id(side), how);
  const { selection } = await ok('select', ...target);
  assert.equal(selection.node.test_id, id(side));
  assert.deepEqual(selection.node.keys, []);
  return selection;
}

function receipt(result, before, cut, old, replacement, actual) {
  const end = cut + old.length;
  assert.equal(before.slice(cut, end), old, 'fixture preimage');
  assert.equal(actual, before.slice(0, cut) + replacement + before.slice(end), 'written source owner');
  assert.deepEqual(result.place, {
    file: 'app.contract',
    start: Buffer.byteLength(before.slice(0, cut)),
    end: Buffer.byteLength(before.slice(0, end)),
    was: old,
  }, 'pre-edit byte range');
  assert.match(result.edit, /\S/, 'accepted edit id');
}

function paddingAt(source, side) {
  const line = source.split('\n').find(line => line.endsWith('testId=`pane-${side}`:') &&
    line.includes(side === 'left' ? 'gap=6 ' : 'gap=9 '));
  return source.indexOf(line) + line.indexOf('padding=') + 'padding='.length;
}

function refused(call, why, checkpoint) {
  const { answer } = call;
  assert.equal(answer.findings[0]?.id, why, JSON.stringify(answer));
  assert.equal(answer.result.checkpoint, checkpoint);
}

for (const how of ['point', 'node', 'id']) {
  test(`held style reaches both panes by ${how}`, () => withBrowser(async ({ ok, edit, read, page }) => {
    let previous;
    for (const [i, side] of sides.entries()) {
      const selected = await select(ok, page, side, how);
      const before = read();
      const cut = paddingAt(before, side);
      const result = passed(await edit('padding', ...value(16), ...(i ? expect(12) : [])));
      receipt(result, before, cut, '12', '16', read());
      assert.notEqual(result.edit, previous);
      previous = result.edit;
      const panes = await geometry(page);
      assert.deepEqual(panes.map(box => box.slice(0, 2)), [[16, 16], i ? [16, 16] : [12, 12]]);
      const held = (await ok('show')).selection;
      assert.deepEqual(held.node, selected.node, 'the selected mounted node survives');
    }
  }), 30_000);
}

test('held style refuses missing and stale selections and an incorrect expectation', () =>
  withBrowser(async ({ ok, edit, read, page }) => {
    const absent = await ok('show');
    refused(await edit('padding', ...value(16)), 'session.no-selection', absent.checkpoint);
    assert.equal(read(), fixture);
    const selected = await select(ok, page, 'left', 'node');
    const before = await ok('show');
    const mismatch = await edit('padding', ...value(16), ...expect('12.00'));
    refused(mismatch, 'session.expectation', before.checkpoint);
    assert.match(mismatch.answer.findings[0].message, /12.*app\.contract/);
    assert.equal(read(), fixture);
    assert.deepEqual((await ok('show')).selection, selected);
    await ok('open', '/away');
    const away = await ok('show');
    assert.equal(away.selection.reason, 'not_mounted');
    refused(await edit('padding', ...value(16)), 'session.no-selection', away.checkpoint);
    assert.equal(read(), fixture);
  }), 30_000);

test('a navigation after the selection read aborts before the style offer', () =>
  withBrowser(async ({ ok, edit, read, page }) => {
    const selected = await select(ok, page, 'left', 'node');
    const before = await ok('show');
    const layout = await geometry(page);
    await page(() => {
      const host = document.body.sessionHost;
      const read = host.readSelected;
      host.readSelected = function (...args) {
        host.readSelected = read;
        const selected = read.apply(this, args);
        history.pushState(history.state, '', location.href);
        return selected;
      };
    });
    refused(await edit('padding', ...value(16)), 'session.no-selection', before.checkpoint);
    assert.equal(read(), fixture);
    assert.deepEqual(await geometry(page), layout);
    assert.deepEqual((await ok('show')).selection, selected);
    const retry = passed(await edit('padding', ...value(16)));
    receipt(retry, fixture, paddingAt(fixture, 'left'), '12', '16', read());
  }), 30_000);

test('held style refuses a binding or a changed publication shape', () =>
  withBrowser(async ({ ok, edit, read, page }) => {
    const selected = await select(ok, page, 'left', 'point');
    const checkpoint = (await ok('show')).checkpoint;
    for (const args of [value(0.3), remove]) {
      const call = await edit('opacity', ...args);
      assert.match(call.answer.findings[0]?.message ?? '', /binds.*opacity.*faded/);
      assert.equal(call.answer.result.checkpoint, checkpoint);
      assert.equal(read(), fixture);
    }
    const branched = await edit('padding', ...remove, ...expect(12));
    assert.match(branched.answer.findings[0]?.message ?? '', /edited page differs beyond its styles/);
    assert.equal(branched.answer.result.checkpoint, checkpoint);
    assert.equal(read(), fixture);
    assert.deepEqual((await ok('show')).selection, selected);
  }), 30_000);

test('the held writer removes and appends an attribute on a layout node', () =>
  withBrowser(async ({ ok, edit, read, page, reconnect }) => {
    const selected = (await ok('select', 'literal')).selection;
    const checkpoint = (await ok('show')).checkpoint;
    const literalPadding = () => page(() => getComputedStyle(document.querySelector('[data-testid="literal"]')).paddingTop);
    assert.equal(await literalPadding(), '12px');
    let cut = fixture.indexOf(' padding=12 testId="literal"');
    const wrong = await edit('padding', ...remove, ...expect(99));
    refused(wrong, 'session.expectation', checkpoint);
    const removed = passed(await edit('padding', ...remove, ...expect(12)));
    receipt(removed, fixture, cut, ' padding=12', '', read());
    assert.equal(await literalPadding(), '0px');
    const absent = read();
    const missing = await edit('padding', ...remove);
    assert.match(missing.answer.findings[0]?.message ?? '', /does not author/);
    assert.equal(missing.answer.result.checkpoint, removed.checkpoint);
    assert.equal(read(), absent);
    const appendExpected = await edit('padding', ...value(7), ...expect(12));
    refused(appendExpected, 'session.expectation', removed.checkpoint);
    cut = absent.indexOf('testId="literal"') + 'testId="literal"'.length;
    const appended = passed(await edit('padding', ...value(7)));
    receipt(appended, absent, cut, '', ' padding=7', read());
    assert.equal(await literalPadding(), '7px');
    assert.deepEqual((await ok('show')).selection.node, selected.node);
    await ok('reopen', appended.checkpoint);
    await reconnect();
    assert.deepEqual((await ok('show')).selection.node, selected.node);
    const next = passed(await edit('padding', ...value(12), ...expect(7)));
    assert.notEqual(next.edit, appended.edit);
    assert.equal(await literalPadding(), '12px');
    assert.equal(read(), absent.slice(0, cut) + ' padding=12' + absent.slice(cut));
  }), 30_000);

test('selecting a keyed instance edits its shared declaration and retains the selected key', () =>
  withBrowser(async ({ ok, edit, read, page }) => {
    const chosen = (await ok('select', 'keyed-second')).selection;
    assert.deepEqual(chosen.node.keys, [JSON.stringify('second')]);
    const cut = fixture.indexOf('padding=12 testId=`keyed-') + 'padding='.length;
    await measureSelectionReads(page, false);
    const output = passed(await edit('padding', ...value(16)));
    const work = await page(() => self.heldEditWork);
    boundedReads(work, 2);
    console.log('held keyed selection carrier work', JSON.stringify(work));
    receipt(output, fixture, cut, '12', '16', read());
    assert.deepEqual(await page(() => ['first', 'second'].map(key => {
      const node = document.querySelector('[data-testid="keyed-' + key + '"]');
      return node.firstElementChild.getBoundingClientRect().x - node.getBoundingClientRect().x;
    })), [16, 16]);
    assert.deepEqual((await ok('show')).selection.node, chosen.node);
  }), 30_000);

test('a targetless edit check rejects resolving the selection to another declaration', () =>
  withBrowser(async ({ ok, edit, read, page }) => {
    await select(ok, page, 'left', 'node');
    const { checkpoint } = await ok('show');
    await page(() => {
      const host = document.body.sessionHost;
      const read = host.selectionNode;
      const right = read.call(host, { target: { test_id: 'pane-right' } }).Ok;
      const { start, end } = right.site.source;
      host.selectionNode = function (request) {
        if (!request.site) return read.call(this, request);
        return read.call(this, { site: {
          place: { file: right.file, start, end }, keys: right.node.keys,
        } });
      };
    });
    const wrongOwner = await edit('padding', ...value(16));
    assert.equal(read(), fixture, 'a redirected selection must leave source unchanged');
    refused(wrongOwner, 'session.refused', checkpoint);
    assert.match(wrongOwner.answer.findings[0].message, /held authored identity/);
  }), 30_000);

const boundStyle = 'opacity=(faded == 1 ? 0.7 : 1)';
assert.equal(fixture.split(boundStyle).length - 1, 2);
const releaseFixture = fixture.replaceAll(boundStyle, 'opacity=0.7').replace('  state faded = 1\n', '');

test('live changes agree with the release layout with and without scripts', () =>
  withBrowser(async ({ app, env, ok, edit, page }) => {
    const browser = await suiteBrowser('chromium', { timeout: 10000 });
    try {
      const cold = await browser.newPage({ javaScriptEnabled: false });
      const live = await browser.newPage();
      const releaseGeometry = page => page.evaluate(() => {
        const find = id => document.querySelector(`[data-testid="${id}"]`);
        const offsets = ['left', 'right'].map(side => {
          const box = find('pane-' + side).getBoundingClientRect();
          const child = find(side + '-text').getBoundingClientRect();
          return [child.x - box.x, child.y - box.y, box.width, box.height];
        });
        return [offsets, getComputedStyle(find('literal')).paddingTop];
      });
      let serial = 0;
      const compare = async () => {
        const out = join(app, 'release-' + ++serial);
        passed(await command(app, env, '--static-web', 'build', '.', '--out', out));
        const url = pathToFileURL(join(out, 'index.html')).href;
        await cold.goto(url);
        await live.goto(url);
        const padding = await page(() => getComputedStyle(document.querySelector('[data-testid="literal"]')).paddingTop);
        const current = [await geometry(page), padding];
        assert.deepEqual(await releaseGeometry(cold), current, 'cold release geometry');
        assert.deepEqual(await releaseGeometry(live), current, 'script-enabled release geometry');
      };
      await compare();
      await select(ok, page, 'left', 'point');
      await edit('padding', ...value(16)).then(passed);
      await compare();
      await ok('select', 'literal');
      await edit('padding', ...remove).then(passed);
      await compare();
      await edit('padding', ...value(7), ...expect('')).then(passed);
      await compare();
    } finally {
      await browser.browser.close();
    }
  }, releaseFixture), 30_000);

test('a recovered style edit returns a receipt allowed by the operation schema', () =>
  withBrowser(async ({ app, env, ok, edit, page, read, reconnect }) => {
    await ok('select', 'literal');
    await page(() => {
      const host = document.body.sessionHost;
      const finish = host.finishEdit;
      host.finishEdit = function (id, accepted) {
        const settled = finish.call(this, id, accepted);
        if (settled === 'settled' && accepted) throw Error('The page lost the edit acknowledgement');
        return settled;
      };
    });
    const result = passed(await edit('padding', ...value(16)));
    const cut = fixture.indexOf('padding=12 testId="literal"') + 'padding='.length;
    receipt(result, fixture, cut, '12', '16', read());
    assert.equal(result.applied, 'reopen');
    await reconnect();
    assert.equal(await page(() => getComputedStyle(document.querySelector('[data-testid="literal"]')).paddingTop), '16px');
    assert.equal((await ok('show')).checkpoint, result.checkpoint);
    const { operations: [row] } = passed(await command(app, env, 'ops', 'set-style'));
    const { properties, required } = row.output_schema.properties.result.anyOf.find(schema =>
      schema.required?.includes('applied'));
    assert.deepEqual(Object.keys(result).sort(), [...required].sort(), 'the recovered receipt has the required fields');
    assert(properties.applied.enum.includes(result.applied),
      `the recovered receipt's applied value ${result.applied} is outside ${properties.applied.enum.join(', ')}`);
  }), 30_000);

test('wall time of named and held style edits on one declaration', () =>
  withBrowser(async ({ ok, run, edit }) => {
    await ok('select', 'literal');
    const readings = { named: [], held: [] };
    for (const size of [16, 17, 18, 19, 20]) {
      for (const mode of ['named', 'held']) {
        const call = mode === 'named'
          ? await run('set-style', 'literal', '--property', 'padding', ...value(size))
          : await edit('padding', ...value(size + 5));
        passed(call);
        readings[mode].push(call.end - call.start);
      }
    }
    console.log('set-style wall ms', JSON.stringify(readings));
  }), 30_000);

function wideAndDeep(siblings, depth) {
  const child = ' '.repeat(6 + 2 * depth);
  return [
    'component App',
    '  view',
    '    column',
    '      text "Sibling [data-site]"',
    ...Array.from({ length: siblings - 1 }, (_, index) => `      text "Sibling ${index + 1}"`),
    ...Array.from({ length: depth }, (_, index) => ' '.repeat(6 + 2 * index) + 'column'),
    child + 'column padding=12 testId="meter"',
    child + '  text "Selected"',
    '',
  ].join('\n');
}

test('held selection carrier work at two widths and depths', async () => {
  for (const siblings of [8, 64]) {
    for (const depth of [4, 16]) {
      await withBrowser(async ({ ok, edit, page, read }) => {
        const selected = await ok('select', 'meter');
        const started = performance.now();
        await measureSelectionReads(page, false);
        passed(await edit('padding', ...value(16)));
        const work = await page(() => self.heldEditWork);
        console.log('held selection carrier work', JSON.stringify({
          siblings, depth, work, ms: performance.now() - started,
        }));
        boundedReads(work, 1);
        assert.equal((await ok('show')).selection.node.node, selected.selection.node.node);
        assert.match(read(), /padding=16 testId="meter"/);
        assert(await page(() => document.body.innerText.includes('Sibling [data-site]')));
      }, wideAndDeep(siblings, depth));
    }
  }
}, 30_000);

test('the held selection bound rejects a whole-tree reader', () =>
  withBrowser(async ({ ok, edit, page, read }) => {
    await ok('select', 'meter');
    await measureSelectionReads(page, true);
    passed(await edit('padding', ...value(16)));
    assert.match(read(), /padding=16 testId="meter"/);
    const work = await page(() => self.heldEditWork);
    assert.throws(() => boundedReads(work, 1), /selectionNode visited .* mounted candidates, bound 1/);
  }, wideAndDeep(64, 16)), 30_000);
