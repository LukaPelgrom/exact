// Seeds for the census's holds on its inputs.
import { expect, test } from 'bun:test';
import { join, resolve } from 'node:path';
import { LINUX_ART, classify, engine, notGames, places, heldToPin, unreachable } from './places.mjs';

const root = '/repo';
// The metadata the table names: each place as its package's target.
function metadata(extra = []) {
  const packages = new Map();
  for (const place of Object.keys(places).concat(notGames, unreachable)) {
    const [dir, kind] = place.split(' ');
    const p = packages.get(dir) ?? { manifest_path: join(root, 'game', dir, 'Cargo.toml'), targets: [] };
    const [k, name] = kind.split(':');
    p.targets.push(k === 'cdylib' ? { kind: ['cdylib'], crate_types: ['cdylib'], name: dir }
      : k === 'lib' ? { kind: ['lib'], crate_types: ['lib'], name: dir }
      : { kind: [k], crate_types: ['bin'], name });
    packages.set(dir, p);
  }
  for (const dir of engine) packages.set(dir, { manifest_path: join(root, 'game', dir, 'Cargo.toml'), targets: [] });
  for (const [dir, target] of extra) {
    const p = packages.get(dir) ?? { manifest_path: join(root, 'game', dir, 'Cargo.toml'), targets: [] };
    p.targets.push(target);
    packages.set(dir, p);
  }
  return { packages: [...packages.values()] };
}

test('every place is classified and games come from the table', () => {
  const cases = classify(metadata(), root);
  expect(cases.belfry.sort()).toEqual(['belfry', 'belfry-migration', 'native-belfry']);
  expect(cases[''].sort()).toEqual(['canvas2d', 'compare-simulation', 'drift-preview',
    'forest-simulation', 'native-overlay-tracking']);
  expect(cases['look-rows-fixture'].sort()).toEqual(['look-rows', 'native-look-rows']);
  expect(cases['look-rows-literal']).toEqual(['look-literals']);
});

test('the game workspace holds the places the table names and no other', () => {
  const repo = resolve(import.meta.dir, '../../../..');
  const read = Bun.spawnSync(['cargo', 'metadata', '--no-deps', '--format-version', '1', '--locked',
    '--manifest-path', 'game/Cargo.toml'], { cwd: repo, stderr: 'inherit' });
  expect(read.exitCode).toBe(0);
  expect(() => classify(JSON.parse(read.stdout.toString()), repo)).not.toThrow();
});

test('a new example in a game package is refused', () => {
  const extra = [['fixtures/drift', { kind: ['example'], crate_types: ['bin'], name: 'glow' }]];
  expect(() => classify(metadata(extra), root)).toThrow('unnamed fixtures/drift example:glow');
});

test('a new package is refused', () => {
  const extra = [['fixtures/orchard', { kind: ['cdylib'], crate_types: ['cdylib'], name: 'orchard' }]];
  expect(() => classify(metadata(extra), root)).toThrow('classify game/fixtures/orchard');
});

test('art is held to its pin, and to the recorded corpus only on Linux', () => {
  const pinned = 'a'.repeat(64);
  heldToPin(pinned, pinned, 'darwin');
  heldToPin(LINUX_ART, pinned, 'linux');
  expect(() => heldToPin(LINUX_ART, pinned, 'darwin')).toThrow('its pin is');
  expect(() => heldToPin('b'.repeat(64), pinned, 'linux')).toThrow('its pin is');
});
