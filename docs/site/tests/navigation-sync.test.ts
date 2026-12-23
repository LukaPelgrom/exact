import { expect, test } from 'bun:test';
import { statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import workflow from '../../../.github/workflows/docs.yml';
import { sections } from '../constants/navigation.ts';
import { isRecipe, RECIPE_FOLDER } from '../tools/recipes.ts';

const repoRoot = resolve(import.meta.dir, '../../..');
const guides = new Set<string>();
const watched = new Set([`${RECIPE_FOLDER}/**`]);
// The generator reads every source before it filters out hidden pages.
for (const { pages } of sections) {
  for (const { source } of pages) {
    if (!source.startsWith('@main/')) continue;
    const guide = source.slice('@main/'.length);
    guides.add(guide);
    if (!isRecipe(source)) watched.add(guide);
  }
}

test('each @main/ source in navigation.ts is a file', () => {
  expect(guides.size).toBeGreaterThan(0);
  const missing = [...guides].filter(path => !statSync(join(repoRoot, path), { throwIfNoEntry: false })?.isFile());
  expect(missing).toEqual([]);
});

for (const event of ['push', 'pull_request'] as const) {
  test(`docs.yml on.${event}.paths matches the site inputs and @main/ guides`, () => {
    const expected = ['docs/**', 'modules/registry/declarations/**', 'package.json', '.github/workflows/docs.yml', ...watched];
    expect(workflow.on[event].paths.toSorted()).toEqual(expected.sort());
  });
}
