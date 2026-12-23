// `game ship` (LLP 1183.009 O4), the one command of a game's directory that builds
// deliveries. It is apart from the others so that their checks link no page build.
import { constants, copyFileSync, cpSync, existsSync, lstatSync, lutimesSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { assertLock, cargoEnv, holds, readGame, Refusal, sourced } from './line.mjs';
import { seedLock } from './new.mjs';
import { captureSnapshot } from './snapshot.mjs';
import { deliveries, prove, run, test } from './tool.mjs';

/** What a first stable record may read over `tier`: what the engine's records allow its starter
 * of that tier, which is the prebuilt std every stable page carries. */
export async function stableAllowance(engine, tier) {
  const records = JSON.parse(readFileSync(join(engine, 'game/web/bytes-recorded.json'), 'utf8'));
  for (const kind of readdirSync(join(engine, 'game/starter')).filter(kind => existsSync(join(engine, 'game/starter', kind, 'page.mjs'))).sort()) {
    const starter = (await import(join(engine, 'game/starter', kind, 'page.mjs'))).default;
    const allowed = records[starter.record?.stable || `${starter.name}-stable`]?.tierAllowance;
    if (starter.tier === tier && allowed) return ['--record-allowance', String(allowed.bytes), allowed.for];
  }
  return [];
}

/** Test and prove before delivering either the Mac player or the two web builds. */
export async function ship(game, checks = [], seams = {}) {
  if (checks[0] === '--mac') {
    if (process.platform !== 'darwin' || !game.own) {
      throw new Refusal('the Mac delivery needs a standalone game on macOS', 'run ./game ship --mac in a game made with game new on a Mac');
    }
    return shipMac(game, seams);
  }
  await test(game, [], seams);
  await prove(game, [], seams);
  const engine = realpathSync(game.engine), page = (await import(join(game.dir, 'page.mjs'))).default;
  const allowance = game.own ? await stableAllowance(engine, page.tier) : [];
  for (const delivery of deliveries(game, allowance, checks)) {
    await run([process.execPath, 'game/web/build.mjs', ...delivery], { cwd: engine, env: cargoEnv(game, [], seams.env) });
  }
  if (!checks.length) console.log('ship: WebGPU unchecked. Run ./game ship --webgpu hardware or ./game ship --webgpu software to check both releases.');
  console.log(`ship: publish ${join(game.dir, page.dist ?? 'web/dist')}`);
}

/** The adapter name may contain Metal on either screen. Only the direct host writes this line. */
export function macResult({ exitCode, stderr, stdout }, image) {
  // A held sound consumer appends its sample digest to the state hash.
  const draw = /^([0-9a-f]{16})(?:\nsound [0-9a-f]{16} [1-9]\d* frames at [1-9]\d* Hz)?$/.exec(stdout.trim());
  if (exitCode !== 0 || !stderr.split('\n').includes('screen: direct Metal') || !draw || !image) {
    throw new Refusal('the packaged game did not draw a verified Metal frame', 'check the host output and use exact_game_native::run with the same producers as the page');
  }
  return draw[1];
}

/** Freeze one source for both builds. Only the copy opts out of the host's fallback screen. */
export async function macSnapshot(game, dir, testedDigest, previous) {
  captureSnapshot(game, dir, { delivery: true, expected: testedDigest, previous });
  const source = readGame(dir);
  const native = source.manifest.target?.['cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))']?.dependencies?.['exact-game-native']
    ?? source.manifest.target?.['cfg(not(target_arch = "wasm32"))']?.dependencies?.['exact-game-native']
    ?? source.manifest.dependencies?.['exact-game-native'];
  if (!native?.path || native.features?.includes('wgpu')) {
    throw new Refusal('the Mac player needs the starter’s exact-game-native path dependency', 'use the starter’s native dependency without explicit wgpu features');
  }
  native['default-features'] = false;
  writeFileSync(source.file, Bun.TOML.stringify(source.manifest));
  return source;
}

export function macPackages(game, engine) {
  const key = p => JSON.stringify([p.name, p.version, p.source]);
  const pinned = new Set(game.map(key));
  return game.concat(engine.filter(p => !pinned.has(key(p))));
}

export function macLock(game, dir, env) {
  const lock = dir => Bun.TOML.parse(readFileSync(join(dir, 'Cargo.lock'), 'utf8'));
  const checked = lock(game.dir), engine = lock(join(game.engine, 'game'));
  const seed = { ...checked, package: macPackages(checked.package, engine.package) };
  sourced(game, seedLock(dir, game.engine, env, Bun.TOML.stringify(seed)));
  const resolved = lock(dir).package;
  assertLock(resolved, seed.package);
  assertLock(resolved, engine.package);
  return seed.package;
}

export function writeMacBaker(game, file, pins) {
  let name = 'exact-standalone-bake';
  while (pins.some(p => p.name === name)) name += '-private';
  const dependencies = { authored: { package: game.name, path: game.dir } };
  for (const library of ['game/bake', 'game/core', 'game/web', 'gpu/bake', 'gpu/device', 'gpu/manifest']) {
    dependencies['exact-' + library.replace('/', '-')] = { path: join(game.engine, library) };
  }
  writeFileSync(file, Bun.TOML.stringify({
    workspace: {},
    package: { name, version: '0.0.0', edition: '2021' },
    bin: [{ name, path: join(game.engine, 'game/dev/metal.rs') }],
    dependencies,
    profile: { release: game.manifest.profile.release },
  }));
  return name;
}

async function macInputs(work) {
  const engine = join(realpathSync(work), 'pin');
  // Git filters can change the bytes Cargo reads at the same commit.
  const paths = await Bun.$`find . -mindepth 1 -path ./.git -prune -o -print0`.cwd(engine).text();
  const files = new Set(paths.split('\0').slice(0, -1).sort().map(file => join(engine, file)));
  const hash = new Bun.CryptoHasher('sha256');
  for (const file of files) {
    const stat = lstatSync(file);
    const target = stat.isSymbolicLink() ? realpathSync(file) : file;
    const single = stat.nlink === 1 && (stat.isFile() || (stat.isSymbolicLink() && (target === engine || files.has(target))));
    if (!stat.isDirectory() && !single) throw new Refusal(`${file} is a special file or linked outside the private checkout`, 'use files or internal symlinks');
    const bytes = stat.isDirectory() ? '' : stat.isSymbolicLink() ? readlinkSync(file, 'buffer') : readFileSync(file);
    hash.update(JSON.stringify([file, target, stat.mode, bytes.length])).update(bytes);
  }
  return { files, key: hash.digest('hex') + '.' };
}

export async function freezeMac(game, work) {
  const engine = join(work, 'pin'), retired = join(work, 'retired');
  await run(['git', 'clone', '--quiet', '--no-checkout', realpathSync(game.engine), engine]);
  await run(['git', '-C', engine, 'checkout', '--quiet', '--detach', game.line]);
  const { files, key } = await macInputs(work);
  const cache = join(dirname(work), readdirSync(dirname(work)).find(name => name.startsWith(key)) ?? key + crypto.randomUUID());
  const cwd = join(work, basename(cache).slice(-24), 'source');
  if (lstatSync(cache, { throwIfNoEntry: false })) renameSync(cache, retired);
  if (lstatSync(retired, { throwIfNoEntry: false })?.isDirectory() &&
      !(await Bun.$`find . ! -type d ! -type f ! '(' -type l -path ./source/engine ')'`.cwd(retired).text())) {
    cpSync(retired, dirname(cwd), { recursive: true, preserveTimestamps: true, mode: constants.COPYFILE_FICLONE, filter: (_, to) => dirname(to) !== cwd || to === join(cwd, 'target') });
    for (const file of files) lutimesSync(file, 1, 1);
  }
  const previous = await Bun.file(join(dirname(cwd), 'inputs.json')).json().catch(() => null);
  const snapshot = captureSnapshot({ ...game, engine }, cwd, { delivery: true, previous });
  if (previous?.digest !== snapshot.digest) writeFileSync(join(dirname(cwd), 'inputs.json'), JSON.stringify({ digest: snapshot.digest, since: Date.now() }));
  return { ...snapshot, previous, cwd, cache };
}

export function checkMacPin(pin, ...games) {
  if (games.some(game => realpathSync(game.engine) !== pin)) throw new Error('engine link changed during Mac delivery');
}

export async function shipMac(game, seams = {}) {
  const { cargoArtifact } = await import('../scripts/artifact.mjs');
  const { decodePng } = await import('./inspect.mjs');
  const env = cargoEnv(game, [], seams.env);
  const work = join(env.CARGO_TARGET_DIR, 'mac', 'building');
  if (!/^[a-z][a-z0-9_-]*$/.test(game.name)) throw new Refusal('invalid package name for a Mac app', 'use a lowercase Cargo name');
  mkdirSync(dirname(work), { recursive: true });
  // Only the builder holding this directory may take or return compiler outputs.
  try { mkdirSync(work); }
  catch (error) {
    if (error.code !== 'EEXIST') throw error;
    throw new Refusal(`another Mac build holds ${work}`, 'retry after it finishes. After a crash, wait for Cargo and all build scripts to exit before moving the directory aside');
  }
  try {
    const { digest, engineRoot: pin, cache, cwd, previous } = await freezeMac(game, work);
    const checked = readGame(cwd);
    checkMacPin(pin, checked);
    await test(checked, [], seams);
    await prove(checked, [], seams);
    const out = join(work, 'product');
    const app = join(out, game.name + '.app'), contents = join(app, 'Contents');
    const bin = join(contents, 'MacOS', game.name), shaders = join(contents, 'Resources', 'game.shaders');
    const build = (file, name, env) => cargoArtifact(['build', '--release', '--locked', '--manifest-path', file, '--bin', name],
      { name, kind: 'bin', executable: true }, { cwd, env, inherit: false });
    mkdirSync(join(contents, 'MacOS'), { recursive: true });
    mkdirSync(join(contents, 'Resources'));
    checkMacPin(pin, checked);
    const source = await macSnapshot(checked, join(work, 'source'), digest, previous);
    const pins = macLock(checked, source.dir, env);
    const check = expected => {
      checkMacPin(pin, checked, source);
      return captureSnapshot(source, join(work, 'check'), { delivery: true, expected });
    };
    const frozen = check().digest;
    const manifest = join(mkdtempSync(join(work, 'baker-')), 'Cargo.toml');
    const baker = writeMacBaker(source, manifest, pins);
    macLock(checked, dirname(manifest), env);
    const bake = await build(manifest, baker, {
      ...env, CARGO_TARGET_DIR: join(dirname(cwd), 'baker'),
      CARGO_BUILD_BUILD_DIR: cargoEnv(checked).CARGO_TARGET_DIR,
    });
    await run([bake, shaders], { cwd, env });
    check(frozen);
    const player = await build(source.file, game.name, {
      ...cargoEnv(game, ['--cfg', 'exact_baked_shaders'], seams.env), CARGO_TARGET_DIR: join(dirname(cwd), 'player'),
    });
    check(frozen);
    copyFileSync(player, bin);
    const info = readFileSync(join(pin, 'game/dev/Info.plist'), 'utf8').trimEnd();
    writeFileSync(join(contents, 'Info.plist'), info.replaceAll('APP_NAME', game.name).replace('APP_SLUG', game.name.replaceAll('_', '-')));
    await run(['/usr/bin/codesign', '--force', '--sign', '-', app], { cwd, env });
    await run(['/usr/bin/codesign', '--verify', '--strict', app], { cwd, env });
    const png = join(out, 'first.png');
    // Opening the preview must not prime the player's archive, supply missing game files,
    // reach a save in the default folder or leave one beside the archive.
    const home = join(work, 'preview-home');
    mkdirSync(home);
    const preview = { HOME: home, PATH: '/usr/bin:/bin', EXACT_METAL_ARCHIVE_DIR: join(work, 'preview-cache') };
    const child = Bun.spawn([bin, '--held', '--ticks', '2', '--size', '640x360', '--hash', '--screenshot', png],
      { cwd: home, env: preview, stdout: 'pipe', stderr: 'pipe', timeout: 60_000 });
    const [exitCode, stdout, stderr] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
    process.stderr.write(stderr);
    const image = existsSync(png) && decodePng(readFileSync(png));
    const hash = macResult({ exitCode, stdout, stderr }, image.width === 640 && image.height === 360);
    const zip = game.name + '-Mac.zip';
    await run(['/usr/bin/ditto', '-c', '-k', '--keepParent', '--norsrc', '--noextattr', app, join(out, zip)], { cwd, env });
    checkMacPin(pin, checked, source);
    holds(checked);
    const release = await publishMac(game, out, dirname(cwd), cache, digest);
    console.log(`ship: direct Metal, tick 2, hash ${hash}, preview ${join(release, 'first.png')}`);
    console.log(`ship: signed locally without notarization\nship: publish ${join(release, zip)}`);
  } catch (error) {
    if (error instanceof Refusal) throw error;
    throw new Refusal(error.message, 'check the Metal toolchain and the starter game interface, then retry ./game ship --mac');
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

export async function publishMac(game, out, build, cache, digest) {
  if (!basename(cache).startsWith((await macInputs(dirname(out))).key)) throw new Error('engine inputs changed during Mac delivery');
  holds(game);
  captureSnapshot(game, join(dirname(out), 'live'), { delivery: true, expected: digest });
  const release = join(mkdtempSync(join(dirname(cache), 'delivery-')), 'Play');
  renameSync(build, cache);
  renameSync(out, release);
  return release;
}
