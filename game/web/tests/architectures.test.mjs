import assert from 'node:assert/strict';
import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { machine, tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'bun:test';

const driver = 'game/scripts/architectures', x86 = 'x86_64-apple-darwin';
const legs = [machine(), x86, 'wasm32', 'wasm32-optimized'];
const histories = ['run', 'loaded', 'restarted'];

async function fixture(body) {
  const dir = await mkdtemp(join(tmpdir(), 'game architecture '));
  const trace = join(dir, 'trace'), module = join(dir, 'module.wasm'), source = await readFile(driver, 'utf8');
  const script = (name, text) => writeFile(join(dir, name), '#!/bin/sh\n' + text, { mode: 0o755 });
  const helper = (name, text) => writeFile(join(dir, 'game/scripts', name), text);
  try {
    for (const file of ['package.json', 'game/web/bun-pin.mjs', 'game/dev/line.mjs']) {
      await mkdir(dirname(join(dir, file)), { recursive: true });
      await copyFile(file, join(dir, file));
    }
    await mkdir(join(dir, 'game/scripts'));
    await writeFile(module, 'module');
    await script('arch', '[ "$*" = "-x86_64 /usr/bin/true" ] && [ "$FAULT" != unavailable ]\n');
    await script('cargo', `case "$*" in *--target*x86_64*) leg=${x86};; *) leg=${machine()};; esac
      while [ "$#" -gt 0 ] && [ "$1" != -- ]; do shift; done
      history=$2
      [ "$history" != write ] || exit 0
      echo "$leg $history" >> "$TRACE"
      if [ "$leg" = "${x86}" ]; then
        [ "$FAULT" != x86-missing ] || exit 1
        [ "$FAULT" != x86-empty ] || exit 0
      fi
      if [ "$FAULT" = "$leg $history" ]; then echo '0 0x9999 0x5678'; else printf '0 0x1234 0x5678\\r\\n'; fi\n`);
    await helper('artifact.mjs', 'console.log(process.env.MODULE);');
    await helper('optimizer.mjs', 'await Bun.write(process.argv[3], "optimized");');
    await helper('architectures.mjs', `
      import { appendFileSync, readFileSync } from 'node:fs';
      const leg = readFileSync(process.argv[2], 'utf8') === 'optimized' ? 'wasm32-optimized' : 'wasm32';
      const step = leg + ' ' + (process.argv[4] ?? 'run');
      appendFileSync(process.env.TRACE, step + '\\n');
      console.log(process.env.FAULT === step ? '0 0x9999 0x5678' : '0 0x1234 0x5678');
    `);
    await body(async (fault = '', args = ['--histories'], mutate) => {
      const text = mutate ? mutate(source) : source;
      if (mutate) assert.notEqual(text, source);
      await writeFile(join(dir, driver), text);
      await writeFile(trace, '');
      const child = Bun.spawn([process.execPath, join(dir, driver), ...args, 'fixture', 'drive'], {
        stdout: 'pipe', stderr: 'pipe', env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, TRACE: trace, FAULT: fault, MODULE: module },
      });
      const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
      return { code, out, err, ran: (await readFile(trace, 'utf8')).trim().split('\n').sort() };
    });
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

test('architecture comparisons require agreement from executable x86 and both Wasm legs', () => fixture(async run => {
  const check = good => {
    assert.equal(good.code, 0, good.err);
    assert.deepEqual(good.ran, legs.map(leg => `${leg} run`).sort());
    assert(!good.out.includes('history-status'));
  };
  check(await run('', []));
  const skipped = await run('', [], source => source.replace('if (ran)', 'if (false)'));
  assert.throws(() => check(skipped), /deep-equal/);
}));

test.each(['x86-missing', 'x86-empty', `${x86} run`, 'wasm32 run', 'wasm32-optimized run'])('architecture comparison refuses %s', fault => fixture(async run => {
  const bad = await run(fault, []);
  assert.notEqual(bad.code, 0, `${fault} mutation was accepted`);
  if (fault.startsWith('wasm32')) assert.match(bad.err, /hashes first differ at tick 0/);
}));

test('an unavailable x86 target fails only when required', () => fixture(async run => {
  const optional = await run('unavailable', []);
  assert.equal(optional.code, 0, optional.err);
  assert.match(optional.out, /did-not-run=x86_64-apple-darwin/);
  assert.notEqual((await run('unavailable', ['--require', 'x86_64'])).code, 0);
}));

test('each history on every architecture must match the uninterrupted pins', () => fixture(async run => {
  const whole = legs.flatMap(leg => histories.map(history => `${leg} ${history}`)).sort();
  const check = good => {
    assert.equal(good.code, 0, good.err);
    assert.deepEqual(good.ran, whole);
    assert.equal(good.out, `0 0x1234 0x5678\narchitecture-status ran-and-agreed=${legs.join(',')} did-not-run=none\nhistory-status ran-and-agreed=uninterrupted,loaded,restarted on-each-of=${legs.join(',')}\n`);
  };
  check(await run());
  const one = await run('', ['--histories'], source => source.replace("['loaded', 'restarted']", '[]'));
  assert.throws(() => check(one), /deep-equal/);
}));

test.each(legs)('changed pins in a loaded or restarted history fail on %s', leg => fixture(async run => {
  for (const history of ['loaded', 'restarted']) {
    const bad = await run(`${leg} ${history}`);
    assert.notEqual(bad.code, 0, `${history} on ${leg} was accepted`);
    assert(bad.err.startsWith(`the ${history} history differs from the uninterrupted one on ${leg}\nuninterrupted:\n0 0x1234 0x5678\n${history}:\n0 0x9999 0x5678\n`), bad.err);
  }
}));

test('the architecture status self-check refuses helpers changed to accept everything', () => fixture(async run => {
  const args = ['--status-test'];
  assert.equal((await run('', args)).code, 0);
  for (const helper of ['statusValid', 'x86Ran', 'x86Agrees']) {
    const seeded = await run('', args, source => source.replace(new RegExp(`const ${helper} = .*`), `const ${helper} = () => true;`));
    assert.notEqual(seeded.code, 0, `${helper} accepting everything passed its self-check`);
  }
}));

test('the development architecture digest retains its unsigned high bit', async () => {
  const source = await readFile('game/fixtures/plant-life/scripts/three-architectures', 'utf8');
  const expression = source.match(/console\.log\(("0x"\+.*?)\);'/)[1];
  const check = text => assert.equal(new Function('e', `return ${text}`)({ session_new: () => 1, development_hash: () => -1n }), '0xffffffffffffffff');
  check(expression);
  const signed = expression.replace('BigInt.asUintN(64, ', '(');
  assert.notEqual(signed, expression);
  assert.throws(() => check(signed), /strictly equal/);
});
