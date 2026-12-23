// The census's two holds on its inputs: every place in the game workspace a game is built
// from is classified, and Plant Life's art is the corpus its pin names.
import { dirname, join, relative } from 'node:path';

// Every place in the game workspace a game is built from: a package directory and a target.
// A place names each game it builds and the census case that registers its producers ('' for
// a game that registers none). A package the table does not name is refused, and so is a
// target of a game package that the table does not name.
export const places = {
  'fixtures/belfry cdylib': { belfry: 'belfry' },
  'fixtures/belfry bin:exact-game-belfry': { 'native-belfry': 'belfry' },
  'fixtures/belfry example:migration_page': { 'belfry-migration': 'belfry' },
  'fixtures/bridge cdylib': { bridge: 'bridge' },
  'fixtures/drift cdylib': { drift: 'drift' },
  // UIKit draws this one, so it registers no producer.
  'fixtures/drift example:drift_preview': { 'drift-preview': '' },
  'fixtures/easel cdylib': { easel: 'easel' },
  'fixtures/easel bin:exact-game-easel': { 'native-easel': 'easel' },
  'fixtures/lantern-isle cdylib': { 'lantern-isle': 'compare-cubes' },
  'fixtures/lantern-field cdylib': { 'lantern-field': 'lantern-field' },
  'fixtures/look-rows example:drawn': { 'look-rows': 'look-rows-fixture' },
  'fixtures/look-rows example:window': { 'native-look-rows': 'look-rows-fixture' },
  'fixtures/look-rows/literal example:plain': { 'look-literals': 'look-rows-literal' },
  'fixtures/plant-life cdylib': { 'plant-life': 'plant-life' },
  'fixtures/plant-life bin:exact-game-plant-life': { 'native-plant-life': 'native-plant-life' },
  'fixtures/plant-life example:frame': { 'plant-life-frame': 'plant-life' },
  'fixtures/plant-life example:gallery': { 'plant-life-gallery': 'native-plant-life' },
  'fixtures/plant-life example:metal_showcase': { 'plant-life-metal-showcase': 'native-plant-life' },
  // Wharf and Cairn register the one producer the bridge's case registers: shapes from a
  // one-texel atlas.
  'fixtures/wharf cdylib': { wharf: 'bridge' },
  'fixtures/cairn cdylib': { cairn: 'bridge' },
  // Grey box: lit solids that glow, under the lit post.
  'fixtures/greybox cdylib': { greybox: 'greybox' },
  'fixtures/greybox bin:exact-game-greybox': { 'native-greybox': 'greybox' },
  'fixtures/greybox example:virtual_controls': { 'greybox-virtual-controls': 'greybox' },
  'guide lib': { guide: 'guide', 'native-guide': 'guide' },
  'native example:appkit_overlay_tracking': { 'native-overlay-tracking': '' },
  'native example:default-entry': { 'native-default-entry': 'bridge' },
  'native example:drift': { 'native-drift': 'drift' },
  'native example:drift-metal': { 'native-drift-metal': 'drift' },
  'native example:drift-vulkan': { 'native-drift-vulkan': 'drift' },
  'native example:lantern-field': { 'native-lantern-field': 'native-lantern-field' },
  'native example:wharf': { 'native-wharf': 'bridge' },
  'native example:wharf-metal': { 'native-wharf-metal': 'bridge' },
  'native example:wharf-vulkan': { 'native-wharf-vulkan': 'bridge' },
  'native/sound example:sounding': { 'native-sounding': 'web-sounding' },
  // The starter registers the one producer the bridge's case registers, on its page and in its window.
  'starter/2d cdylib': { 'starter-2d': 'bridge' },
  'starter/2d bin:exact-game-starter-2d': { 'native-starter-2d': 'bridge' },
  'starter/3d cdylib': { 'starter-3d': 'starter-3d' },
  'starter/3d bin:exact-game-starter-3d': { 'native-starter-3d': 'starter-3d' },
  // The page draws with Canvas 2D.
  'web example:canvas2d_wasm': { canvas2d: '' },
  'web/fixture cdylib': { 'web-fixture': 'web-fixture' },
  'web/sounding cdylib': { 'web-sounding': 'web-sounding' },
  'trials/compare bin:exact-game-compare': { 'compare-cubes': 'compare-cubes',
    'compare-simulation': '', 'forest-simulation': '' },
  'trials/compare/browser cdylib': { 'compare-browser': 'compare-browser' },
};
// Targets of game packages that build no game: schemas, digests, drives and probes.
export const notGames = ['fixtures/arena-shooter example:arena_pins', 'fixtures/arena-shooter example:arena_pins_wasm',
  'fixtures/belfry example:rollback', 'fixtures/belfry example:save_fixture',
  'fixtures/belfry example:schema', 'fixtures/belfry example:sounds',
  'fixtures/belfry example:wasm_drive', 'fixtures/bridge example:schema',
  'fixtures/drift example:hash', 'fixtures/drift example:playtest', 'fixtures/easel example:description',
  'fixtures/easel example:hostile', 'fixtures/easel example:schema',
  'fixtures/lantern-isle example:isle_save', 'fixtures/lantern-isle example:schema',
  'fixtures/lantern-field example:architecture_hash',
  'fixtures/lantern-field example:capability_refusals',
  'fixtures/lantern-field example:lantern_from_scene', 'fixtures/lantern-field example:schema',
  'fixtures/look-rows example:description', 'fixtures/look-rows example:schema',
  'fixtures/look-rows example:undeclared', 'fixtures/look-rows/literal example:schema',
  'fixtures/plant-life example:architecture_hash', 'fixtures/plant-life example:bake_shaders',
  'fixtures/plant-life example:delivery_probe',
  'fixtures/plant-life example:description', 'fixtures/plant-life example:development_save',
  'fixtures/plant-life example:playtest', 'fixtures/plant-life example:schema', 'fixtures/plant-life example:session',
  'fixtures/plant-life example:sounds', 'fixtures/plant-life example:wasm_drive',
  'fixtures/wharf example:schema', 'fixtures/wharf example:wharf_hashes',
  'fixtures/wharf example:wharf_hashes_wasm', 'fixtures/cairn example:cairn_hashes',
  'fixtures/cairn example:cairn_hashes_wasm', 'fixtures/cairn example:schema',
  'fixtures/greybox example:architecture_hash', 'fixtures/greybox example:bake_shaders',
  'fixtures/greybox example:held_drive', 'fixtures/greybox example:motion_hash',
  'fixtures/greybox example:playtest',
  'fixtures/greybox example:schema', 'fixtures/greybox example:sounds',
  'native example:rejected-shader', 'starter/2d example:drive', 'starter/2d example:schema',
  'starter/3d example:drive', 'starter/3d example:schema',
  'web cdylib', 'web example:canvas2d_schema', 'web/fixture example:kept', 'web/fixture example:refusal_probes',
  'web/fixture example:schema', 'web/sounding example:kept', 'web/sounding example:rollback',
  'web/sounding example:schema', 'web/sounding example:sounds',
  'trials/compare/browser example:arguments'];
// Windows whose producers are private to their example, so no guest can register them.
export const unreachable = ['fixtures/greybox example:baths', 'fixtures/greybox example:dusk',
  'native example:live-atlas'];
// Engine and tool packages: their examples and binaries are pages of their own checks.
// Chronobounce and Vector Swarm bake their own bundles with their `bake_shaders` examples,
// so they are here with the pages and the Linux host that run them.
export const engine = ['../android/shell', '../apple/world', 'fixtures/chronobounce', 'fixtures/plant-life-contract-web', 'fixtures/storm', 'fixtures/vector-swarm', 'fixtures/vector-swarm-contract-web', '2d', '3d', 'android', 'android/surface', 'android/surface-ffi', 'asset', 'asset-bake', 'audio', 'audio/web', 'bake', 'bench', 'camera',
  'clips', 'clips/indexed', 'collide', 'collide/rigid', 'core', 'data', 'derive', 'durable', 'foliage', 'foresight', 'fx', 'host', 'hosted', 'id-pass', 'input', 'kinematic', 'math',
  'mesh', 'mesh-gen', 'mount', 'music', 'native/pictures', 'os-text', 'physics/2d', 'physics/3d', 'physics/core', 'physics/heightfields', 'physics/hulls', 'physics/sources', 'player', 'playtest', 'post', 'render-core', 'replay',
  'save-check', 'scenario', 'scene', 'scene-text', 'session', 'sky', 'sound', 'spatial',
  'steer', 'store', 'terrain', 'tiles', 'tools/gpu-census', 'trials/linux', 'web/pictures', 'web/sound', 'web/store'];


/** Each census case's games, from `cargo metadata` of the game workspace at `root`. */
export function classify(metadata, root) {
  const found = [];
  const named = Object.keys(places).concat(notGames, unreachable).sort();
  const games = new Set(named.map(p => p.split(' ')[0]));
  for (const p of metadata.packages) {
    const dir = relative(join(root, 'game'), dirname(p.manifest_path));
    if (engine.includes(dir)) continue;
    if (!games.has(dir)) throw Error(`classify game/${dir} in the shader census's places`);
    for (const t of p.targets) {
      const kind = t.kind.includes('bin') ? 'bin:' + t.name
        : t.kind.includes('example') ? 'example:' + t.name
        : t.crate_types.includes('cdylib') ? 'cdylib'
        : t.kind.includes('lib') && dir === 'guide' ? 'lib' : null;
      if (kind) found.push(dir + ' ' + kind);
    }
  }
  if (found.sort().join('\n') !== named.join('\n')) {
    const missing = found.filter(f => !named.includes(f)), gone = named.filter(n => !found.includes(n));
    throw Error(`update the shader census's places: unnamed ${missing.join(', ') || 'none'}; ` +
      `absent ${gone.join(', ') || 'none'}`);
  }
  const cases = {};
  for (const listed of Object.values(places)) {
    for (const [game, kase] of Object.entries(listed)) (cases[kase] ??= []).push(game);
  }
  return cases;
}

// On Linux the generator writes another corpus (awaited.toml, plant_life_art_linux); only
// that corpus is accepted there.
export const LINUX_ART = 'd2fbce164ebda6d7eafee0b4cf6b85acd3e5156ff3453d7c5b1852b2db407eba';

/** Refuses art that is neither the pinned corpus nor, on Linux, the recorded one. */
export function heldToPin(read, pinned, platform) {
  if (read !== pinned && !(platform === 'linux' && read === LINUX_ART)) {
    throw Error(`Plant Life's art reads ${read}, and its pin is ${pinned}; fix: bun ` +
      'game/fixtures/plant-life/art/pin.mjs <dir> names the change');
  }
}
