import { readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { RECIPE_FOLDER, RECIPE_PATH, RECIPE_SOURCE } from '../tools/recipes.ts';
import type { NavPage } from './navigation.ts';
import { redirects } from './redirects.ts';

const routeOf = (name: string) => name.split('-').filter(Boolean).reduce((route, word) => route + word[0].toUpperCase() + word.slice(1), 'recipe');

export const recipePages: NavPage[] = readdirSync(resolve(import.meta.dir, '../../..', RECIPE_FOLDER))
  .filter(file => file.endsWith('.md'))
  .map(file => file.slice(0, -'.md'.length))
  .filter(name => !Object.hasOwn(redirects, RECIPE_PATH + name))
  .sort()
  .map(name => ({ route: routeOf(name), path: RECIPE_PATH + name, source: `${RECIPE_SOURCE}${name}.md` }));
