// A standalone page builds against a pinned engine and keeps its records beside page.mjs.
// Members share their workspace's builds and records (LLP 1183.009 O4).
import { standaloneCargo } from './line.mjs';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, readFileSync, realpathSync, rmdirSync } from 'node:fs';
import path, { isAbsolute, join, resolve } from 'node:path';

// The root itself has the empty name. Only paths outside it return null.
export function localName(root, file, paths = path) {
  const name = paths.relative(root, file);
  return paths.isAbsolute(name) || name === '..' || name.startsWith('..' + paths.sep) ? null : name;
}

export const pageHeaders = file => ({ 'Content-Type': file.type.split(';', 1)[0] });

// Build scripts such as thiserror's run their own rustc probes. Cargo gives
// them its resolved Rust flags, without the feature limit on Cargo itself.
export async function stablePage(input, run, manifest) {
  const allow = '-Zallow-features=checksum-freshness,proc_macro_span';
  const flags = [allow, '-Zchecksum-freshness', '--config', 'build.fingerprint="content"'];
  const env = { ...input, RUSTC_BOOTSTRAP: '1' };
  const append = (key, flag, separator = ' ') => [input[key], flag].filter(Boolean).join(separator);
  if (input.CARGO_ENCODED_RUSTFLAGS !== undefined) env.CARGO_ENCODED_RUSTFLAGS = append('CARGO_ENCODED_RUSTFLAGS', allow, '\x1f');
  else if (input.RUSTFLAGS !== undefined) env.RUSTFLAGS = append('RUSTFLAGS', allow);
  else {
    // Target flags replace build.rustflags. Ask Cargo which applies without
    // compiling anything or putting the marker in a real build.
    const cfg = await run(['cargo', 'rustc', '--locked', '--manifest-path', manifest, '-Zunstable-options', '--print=cfg'],
      { ...env, CARGO_BUILD_RUSTFLAGS: append('CARGO_BUILD_RUSTFLAGS', '--cfg=exact_game_build_flags') });
    if (/^exact_game_build_flags$/m.test(cfg)) env.CARGO_BUILD_RUSTFLAGS = append('CARGO_BUILD_RUSTFLAGS', allow);
    else flags.push('--config', `target.'cfg(not(exact_game_build_flags))'.rustflags=["${allow}"]`);
  }
  return { flags, env };
}

/** The page reads its checker outputs after the checker has released the bake lock.
 * Keep them and the generated constants together until the build has consumed them. */
export async function withPageContent(game, place, build) {
  if (!game.assets && !game.looks) return build();
  const lock = join(place.scratch, `${game.wasm}.web-building`);
  mkdirSync(place.scratch, { recursive: true });
  try { mkdirSync(lock); }
  catch (error) {
    if (error.code !== 'EEXIST') throw error;
    throw Error(`another build holds ${lock}; fix: retry when it finishes, or remove the empty lock directory if the build was interrupted`);
  }
  try { return await build(); }
  finally { rmdirSync(lock); }
}

/** Append a page's first reading without changing the bytes of earlier rows. */
export function appended(text, kind, row, file = 'the record file') {
  const rows = text.trim() ? JSON.parse(text) : {};
  assert(rows !== null && typeof rows === 'object' && !Array.isArray(rows), `${file} is not rows by name; fix: write it as { "<page>-<toolchain>": { "total": <bytes>, "grow": [] } }`);
  assert(!Object.hasOwn(rows, kind) && row.grow.length === 0, `${file} already holds a "${kind}" row, or the record is no first one; fix: change that row where it stands`);
  const allowance = row.tierAllowance ? [`    "tierAllowance": {"bytes": ${row.tierAllowance.bytes}, "for": ${JSON.stringify(row.tierAllowance.for)}}`] : [];
  const open = text.trimEnd().replace(/\}$/, '').trimEnd() || '{';
  const grown = `${open}${Object.keys(rows).length ? ',' : ''}\n  ${JSON.stringify(kind)}: {\n${[`    "total": ${row.total}`, '    "grow": []', ...allowance].join(',\n')}\n  }\n}\n`;
  assert.deepEqual(JSON.parse(grown), { ...rows, [kind]: row }, `${file} did not take the ${kind} row; fix: end it with its last row's brace and one more`);
  return grown;
}

/** A standalone page builds its checker and mixer through the linked engine's manifest. */
export function placeOf(game, engineRecord, cargo = standaloneCargo) {
  const rows = file => () => JSON.parse(readFileSync(file, 'utf8')), grown = file => (kind, row) => appended(existsSync(file) ? readFileSync(file, 'utf8') : '', kind, row, file);
  const engine = 'game/Cargo.toml';
  const tools = manifest => ({ checker: manifest, mixer: { manifest, pkg: 'exact-game-audio-web' } });
  if (!game.own) return { manifest: engine, ...tools(engine), scratch: 'game/target', target: engine => engine, record: engineRecord, records: rows(engineRecord), appended: grown(engineRecord), remap: [], command: null };
  const dir = existsSync(game.dir) ? realpathSync(game.dir) : resolve(game.dir), record = join(dir, 'page-records.json');
  for (const field of ['looks', 'assets']) {
    const path = game[field];
    assert(path === undefined || (typeof path === 'string' && path.trim() && !isAbsolute(path)),
      `${dir}/page.mjs needs ${field} to name a relative directory; fix: write ${field}: '${field}' or omit the field`);
  }
  const env = cargo(dir, !!(game.looks || game.assets)), scratch = env.CARGO_TARGET_DIR;
  return {
    manifest: join(dir, 'Cargo.toml'), ...tools(join(dir, 'engine', engine)), env, scratch,
    target: (_, nightly) => join(scratch, nightly ? `web-${nightly}` : 'web'),
    record, records: () => existsSync(record) ? rows(record)() : {}, appended: grown(record),
    // The game's sources, and the engine's through its link, are named from one root wherever the game is checked out.
    remap: [`--remap-path-prefix=${dir}=/game`], command: game.looks || game.assets ? null : './game ship',
  };
}

/** The schema a game's example printed, held to the seed its description states. A game
 * that is its own workspace states one; a member may leave it to its schema. */
export function seedHeld(schema, game) {
  const file = `${game.dir}/page.mjs`, printed = schema.match(/^export const seed = (\d+)n;$/m)?.[1];
  if (game.seed === undefined) {
    assert(!game.own, `${file} states no seed; fix: add seed: ${printed ?? '<the seed its worlds start from>'}`);
    return schema;
  }
  const stated = typeof game.seed === 'bigint' ? game.seed : Number.isSafeInteger(game.seed) ? BigInt(game.seed) : -1n;
  assert(stated >= 0n && stated < 2n ** 64n, `${file}'s seed is not a whole number a world starts from; fix: write seed: 1, or a BigInt up to 64 bits`);
  assert(printed !== undefined && BigInt(printed) === stated, `${file} states the seed ${stated}, and the game's schema example prints ${printed ?? 'none'}; fix: write seed: ${printed ?? stated} in page.mjs, or give exact_game_web::schema::print the seed ${stated}`);
  return schema;
}
