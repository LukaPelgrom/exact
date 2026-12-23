import { afterEach, describe, expect, test } from 'bun:test';
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  statSync,
  renameSync,
  symlinkSync,
  utimesSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { buildCacheKey, devCacheRoot, snapshotCargoEnv } from '../build-cache.mjs';
import { readGame, resolvedPackages } from '../line.mjs';
import { captureSnapshot, copyGenerationArtifacts } from '../snapshot.mjs';

const ENGINE = resolve(import.meta.dir, '../../..');
const STARTER = join(ENGINE, 'game/starter/2d');
const temps = [];
const makeTemp = prefix => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  temps.push(dir);
  return dir;
};

afterEach(() => {
  while (temps.length) rmSync(temps.pop(), { recursive: true, force: true });
});

describe('Slice 2 fixed-path frozen snapshots and build cache (LLP 1229 D4)', () => {
  test('workspace-member snapshot synthesizes standalone Cargo.toml with engine symlink and preserves mtimes', async () => {
    const cache = makeTemp('exact-snap-');
    const snapDir = join(cache, 'snapshot');
    const game = readGame(STARTER);
    expect(game.own).toBe(false);

    const first = captureSnapshot(game, snapDir, { verifySource: true });
    expect(first.sourceChanged()).toBe(false);
    expect(first.filesChanged).toBeGreaterThan(0);
    expect(first.filesDeleted).toBe(0);
    expect(lstatSync(join(snapDir, 'engine')).isSymbolicLink()).toBe(true);
    expect(realpathSync(join(snapDir, 'engine'))).toBe(realpathSync(ENGINE));

    const manifest = readFileSync(first.manifestPath, 'utf8');
    expect(manifest).toContain('[workspace]');
    expect(manifest).toContain('[package.metadata.exact-game]');
    const frozen = readGame(snapDir);
    expect(resolvedPackages(frozen).some(p => p.manifest === frozen.file)).toBe(true);
    expect(existsSync(join(snapDir, 'rust-toolchain.toml'))).toBe(true);

    const libPath = join(snapDir, 'src/lib.rs');
    const mtime1 = statSync(libPath).mtimeMs;
    await Bun.sleep(15);

    const second = captureSnapshot(game, snapDir);
    expect(second.digest).toBe(first.digest);
    expect(second.filesChanged).toBe(0);
    expect(second.filesDeleted).toBe(0);
    expect(statSync(libPath).mtimeMs).toBe(mtime1);

    const lock = join(snapDir, 'Cargo.lock');
    writeFileSync(lock, readFileSync(join(ENGINE, 'game/Cargo.lock')));
    const repaired = captureSnapshot(game, snapDir);
    expect(repaired.digest).toBe(first.digest);
    expect(repaired.filesChanged).toBe(1);
  });

  test('snapshot isolates mid-build edits and mirrors deletions cleanly (Law 7)', () => {
    const work = makeTemp('exact-live-');
    const cache = makeTemp('exact-snap-');
    const snapDir = join(cache, 'snapshot');
    writeFileSync(join(work, 'Cargo.toml'), '[package]\nname = "demo"\n');
    writeFileSync(join(work, 'a.txt'), 'v1');
    writeFileSync(join(work, 'b.txt'), 'keep');
    const fakeGame = { dir: work, own: true, engine: ENGINE, name: 'demo' };

    for (const name of ['engine', 'dist', 'target']) {
      mkdirSync(join(work, 'tests', name), { recursive: true });
      writeFileSync(join(work, 'tests', name, 'main.rs'), '#[test] fn catches() { panic!() }');
    }
    for (const name of ['web/node_modules', 'web/target', 'web/.git', 'tests/fixture/target']) {
      mkdirSync(join(work, name), { recursive: true });
      writeFileSync(join(work, name, 'cached'), 'generated');
    }
    const s1 = captureSnapshot(fakeGame, snapDir);
    expect(existsSync(join(snapDir, 'web'))).toBe(false);
    expect(existsSync(join(snapDir, 'tests/fixture/target'))).toBe(false);
    for (const name of ['engine', 'dist', 'target']) {
      expect(readFileSync(join(snapDir, 'tests', name, 'main.rs'), 'utf8')).toContain('fn catches');
    }
    // Live edit + restore does not mutate the already-captured snapshot bytes until next capture.
    writeFileSync(join(work, 'a.txt'), 'v2-during-build');
    expect(readFileSync(join(snapDir, 'a.txt'), 'utf8')).toBe('v1');

    // Cargo proof artifacts live under the snapshot. A refresh must leave them alone.
    const artifact = join(snapDir, 'target', 'drive');
    mkdirSync(join(snapDir, 'target'));
    writeFileSync(artifact, 'compiled');
    // Next snapshot captures edit and mirrors file deletion.
    rmSync(join(work, 'b.txt'));
    const s2 = captureSnapshot(fakeGame, snapDir);
    expect(s2.digest).not.toBe(s1.digest);
    expect(s2.filesChanged).toBe(1);
    expect(s2.filesDeleted).toBe(1);
    expect(readFileSync(artifact, 'utf8')).toBe('compiled');
    expect(readFileSync(join(snapDir, 'a.txt'), 'utf8')).toBe('v2-during-build');
    expect(existsSync(join(snapDir, 'b.txt'))).toBe(false);
  });

  test('a case-only rename keeps the test in the next snapshot', () => {
    const dir = makeTemp('exact-case-'), out = makeTemp('exact-checked-');
    const game = { dir, own: true, engine: ENGINE };
    const tests = join(dir, 'tests');
    mkdirSync(tests);
    writeFileSync(join(tests, 'accept.rs'), 'failing');
    captureSnapshot(game, out);
    renameSync(join(tests, 'accept.rs'), join(tests, 'Accept.rs'));
    captureSnapshot(game, out);
    expect(readFileSync(join(out, 'tests/Accept.rs'), 'utf8')).toBe('failing');
  });

  test('output directory names do not hide ordinary source files in preview or delivery', () => {
    const dir = makeTemp('exact-files-');
    const game = { dir, own: true, engine: ENGINE };
    mkdirSync(join(dir, 'web'));
    mkdirSync(join(dir, 'dist-kept'));
    writeFileSync(join(dir, 'dist'), 'pub const RADIUS: u32 = 5;');
    writeFileSync(join(dir, 'web', 'dist'), 'level one');
    writeFileSync(join(dir, 'dist-kept', 'output'), 'stale');
    for (const delivery of [false, true]) {
      const out = makeTemp('exact-snapshot-');
      captureSnapshot(game, out, { delivery });
      expect(readFileSync(join(out, 'dist'), 'utf8')).toContain('RADIUS');
      expect(readFileSync(join(out, 'web', 'dist'), 'utf8')).toBe('level one');
      expect(existsSync(join(out, 'dist-kept'))).toBe(delivery);
    }
  });

  test('level data in dist reaches both Mac builds even when the page writes elsewhere', () => {
    const dir = makeTemp('exact-levels-');
    const checked = makeTemp('exact-checked-');
    const player = makeTemp('exact-player-');
    const game = { dir, own: true, engine: ENGINE };
    for (const root of ['dist', 'web/dist']) {
      mkdirSync(join(dir, root), { recursive: true });
      writeFileSync(join(dir, root, 'levels.bin'), root);
    }
    const first = captureSnapshot(game, checked, { delivery: true });
    const second = captureSnapshot({ ...game, dir: checked }, player, { delivery: true });
    expect(first.digest).toBe(second.digest);
    for (const root of ['dist', 'web/dist']) {
      expect(readFileSync(join(player, root, 'levels.bin'), 'utf8')).toBe(root);
    }
    writeFileSync(join(checked, 'dist/levels.bin'), 'edited');
    expect(captureSnapshot({ ...game, dir: checked }, player, { delivery: true }).digest).not.toBe(first.digest);
  });

  test('a release build cannot replace the level that passed the proof', () => {
    const dir = makeTemp('exact-levels-');
    const out = makeTemp('exact-verify-');
    const game = { dir, own: true, engine: ENGINE };
    const check = expected => captureSnapshot(game, out, { delivery: true, expected });
    const level = join(dir, 'levels.bin');
    writeFileSync(level, 'tested');
    const { digest } = check();
    expect(check(digest).digest).toBe(digest);
    writeFileSync(level, 'generated during the player build');
    expect(() => check(digest)).toThrow(/changed/);
  });

  test('reserved tool links stay out of the game without hiding links in levels', () => {
    const dir = makeTemp('exact-tools-');
    const out = makeTemp('exact-output-');
    const game = { dir, own: true, engine: ENGINE };
    const take = () => captureSnapshot(game, out, { delivery: true });
    mkdirSync(join(dir, 'target/js-deps'), { recursive: true });
    writeFileSync(join(dir, 'game'), 'start');
    const before = take();
    symlinkSync('target/js-deps', join(dir, 'node_modules'), 'dir');
    writeFileSync(join(dir, '.git'), 'gitdir: other');
    expect(take().digest).toBe(before.digest);
    expect(existsSync(join(out, 'node_modules'))).toBe(false);
    mkdirSync(join(dir, 'levels'));
    symlinkSync('../target/js-deps', join(dir, 'levels/node_modules'), 'dir');
    expect(() => take()).toThrow(/levels.*node_modules/);
  });

  test('a test linked from elsewhere is never silently omitted from a delivery', () => {
    const dir = makeTemp('exact-linked-'), out = makeTemp('exact-checked-');
    mkdirSync(join(dir, 'tests'));
    writeFileSync(join(dir, 'fixture.rs'), 'failing');
    symlinkSync('../fixture.rs', join(dir, 'tests/accept.rs'));
    const game = { dir, own: true, engine: ENGINE };
    expect(() => captureSnapshot(game, out, { delivery: true })).toThrow(/tests.*accept.rs/);
  });

  test('a renamed test directory has the same spelling in both delivery copies', () => {
    const dir = makeTemp('exact-case-'), out = makeTemp('exact-checked-');
    const game = { dir, own: true, engine: ENGINE };
    const tests = join(dir, 'tests');
    mkdirSync(join(tests, 'accept'), { recursive: true });
    writeFileSync(join(tests, 'accept/main.rs'), 'test');
    const take = (source, dest) => captureSnapshot(source, dest, { delivery: true }).digest;
    take(game, out);
    renameSync(join(tests, 'accept'), join(tests, 'temp'));
    renameSync(join(tests, 'temp'), join(tests, 'Accept'));
    const checked = take(game, out);
    expect(take({ ...game, dir: out }, makeTemp('exact-copy-'))).toBe(checked);
  });

  test('two deliveries stay out of a redirected Cargo output inside the game', () => {
    const dir = makeTemp('exact-redirect-');
    const cache = join(dir, '.build');
    mkdirSync(cache);
    symlinkSync('.build', join(dir, 'target'), 'dir');
    writeFileSync(join(dir, 'level'), 'play');
    const out = join(dir, 'target/mac/source');
    const take = () => captureSnapshot({ dir, own: true, engine: ENGINE }, out, { delivery: true });
    const first = take();
    writeFileSync(join(cache, 'compiled'), 'unused');
    expect(take().digest).toBe(first.digest);
    expect(existsSync(join(out, '.build'))).toBe(false);
    expect(readFileSync(join(out, 'level'), 'utf8')).toBe('play');
    expect(readFileSync(join(cache, 'compiled'), 'utf8')).toBe('unused');
  });

  test('a delivery does not recurse into its own Cargo output under another spelling', () => {
    const dir = makeTemp('exact-target-');
    const game = { dir, own: true, engine: ENGINE };
    const output = join(dir, 'Target');
    mkdirSync(output);
    writeFileSync(join(output, 'marker'), 'data');
    const aliases = existsSync(join(dir, 'target'));
    const out = join(dir, 'target', 'mac', 'source');
    const take = () => captureSnapshot(game, out, { delivery: true });
    const first = take();
    expect(take().digest).toBe(first.digest);
    expect(existsSync(join(out, 'Target', 'marker'))).toBe(!aliases);
  });

  test('a literal backslash cannot replace a test in the checked copy', () => {
    if (process.platform === 'win32') return;
    const dir = makeTemp('exact-delivery-'), out = makeTemp('exact-checked-');
    mkdirSync(join(dir, 'tests'));
    writeFileSync(join(dir, 'tests/accept.rs'), 'failing');
    writeFileSync(join(dir, 'tests\\accept.rs'), 'different');
    captureSnapshot({ dir, own: true, engine: ENGINE }, out, { delivery: true });
    expect(readFileSync(join(out, 'tests/accept.rs'), 'utf8')).toBe('failing');
    expect(readFileSync(join(out, 'tests\\accept.rs'), 'utf8')).toBe('different');
  });

  test('a game may enumerate empty levels in both delivery copies', () => {
    const dir = makeTemp('exact-empty-'), out = makeTemp('exact-checked-'), copy = makeTemp('exact-player-');
    const take = (dir, dest) => captureSnapshot({ dir, own: true, engine: ENGINE }, dest, { delivery: true });
    const initial = take(dir, out);
    mkdirSync(join(dir, 'levels/extra'), { recursive: true });
    const checked = take(dir, out);
    expect(checked.digest).not.toBe(initial.digest);
    expect(take(out, copy).digest).toBe(checked.digest);
    expect(statSync(join(copy, 'levels/extra')).isDirectory()).toBe(true);
  });

  test('a data file cannot encode a second path in the snapshot digest', () => {
    const dir = makeTemp('exact-data-'), out = makeTemp('exact-checked-');
    const take = () => captureSnapshot({ dir, own: true, engine: ENGINE }, out).digest;
    writeFileSync(join(dir, 'a'), 'data\0b\0two');
    const one = take();
    writeFileSync(join(dir, 'a'), 'data');
    writeFileSync(join(dir, 'b'), 'two');
    expect(take()).not.toBe(one);
  });

  test('a replacement file can take the name of an old directory', () => {
    const dir = makeTemp('exact-level-'), out = makeTemp('exact-checked-');
    const game = { dir, own: true, engine: ENGINE };
    const levels = join(dir, 'levels');
    mkdirSync(levels);
    writeFileSync(join(levels, 'one'), 'one');
    captureSnapshot(game, out);
    rmSync(levels, { recursive: true });
    writeFileSync(levels, 'all');
    captureSnapshot(game, out);
    expect(readFileSync(join(out, 'levels'), 'utf8')).toBe('all');
  });

  test('delivery copies keep launcher execute bits and notice permission-only edits', () => {
    const dir = makeTemp('exact-mode-'), out = makeTemp('exact-checked-');
    const source = join(dir, 'game'), dest = join(out, 'game');
    const take = () => captureSnapshot({ dir, own: true, engine: ENGINE }, out, { delivery: true });
    writeFileSync(source, 'echo game');
    chmodSync(source, 0o755);
    const before = take();
    expect(statSync(dest).mode & 0o111).toBe(0o111);
    // Cargo's rerun-if-changed compares mtime. chmod alone leaves the old result fresh.
    utimesSync(dest, 1, 1);
    chmodSync(source, 0o644);
    expect(take().digest).not.toBe(before.digest);
    expect(statSync(dest).mode & 0o111).toBe(0);
    expect(statSync(dest).mtimeMs).toBeGreaterThan(1000);
  });

  test('immutable generation directories survive source deletion for back rollback (O11)', () => {
    const cache = makeTemp('exact-gen-');
    const built = join(cache, 'built.wasm');
    writeFileSync(built, Buffer.from([0x00, 0x61, 0x73, 0x6d]));
    const gen1 = join(cache, 'gen/1');
    const res = copyGenerationArtifacts([{ from: built, to: 'fixture.wasm' }], gen1);
    expect(res.files).toEqual([join(gen1, 'fixture.wasm')]);
    rmSync(built);
    expect(readFileSync(join(gen1, 'fixture.wasm'))).toEqual(Buffer.from([0x00, 0x61, 0x73, 0x6d]));
  });

  test('buildCacheKey and devCacheRoot stay strictly outside game/ and preserve cargoEnv isolation', () => {
    const k1 = buildCacheKey({ engineCommit: 'a'.repeat(40), profile: 'dev', target: 'wasm32' });
    const k2 = buildCacheKey({ engineCommit: 'b'.repeat(40), profile: 'dev', target: 'wasm32' });
    expect(k1).not.toBe(k2);
    expect(k1).toHaveLength(16);

    const root = devCacheRoot(STARTER, { EXACT_GAME_DEV_CACHE: '/tmp/exact-dev-test-cache' });
    expect(root.startsWith('/tmp/exact-dev-test-cache/')).toBe(true);
    expect(root.includes('/game/')).toBe(false);

    const env = snapshotCargoEnv(
      { dir: STARTER, own: false, name: 'exact-game-starter-2d' },
      { targetDir: '/tmp/exact-target', env: { PATH: '/usr/bin', RUSTFLAGS: '-C bad' } },
    );
    expect(env.CARGO_TARGET_DIR).toBe('/tmp/exact-target');
    expect(env.RUSTFLAGS).toBeUndefined();
    expect(env.CARGO_ENCODED_RUSTFLAGS).toBe('');
  });
});
