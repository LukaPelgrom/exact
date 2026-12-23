import type { Token } from 'marked';

export const RECIPE_FOLDER = 'contract/reference/docs/recipes';
export const RECIPE_SOURCE = `@main/${RECIPE_FOLDER}/`;
export const RECIPE_PATH = '/docs/recipes/';

const LEAD_MIN = 40;
const LEAD_MAX = 180;
const TITLE_NAMES = ['Android', 'Sign in with Apple'];
const TARGETS_LINE = /^\*\*Targets\*\*(?:\s|$)/;

function hasRelativeLink(token: Token): boolean {
  if (token.type === 'link' || token.type === 'image') return !/^(?:https?:\/\/|mailto:)/i.test(token.href);
  return 'tokens' in token && !!token.tokens?.some(hasRelativeLink);
}

export const isRecipe = (source: string) => source.startsWith(RECIPE_SOURCE);

export function recipeLead(tokens: Token[]): Token | undefined {
  const [heading, next] = tokens.filter(t => t.type !== 'space' && t.type !== 'html');
  if (heading?.type !== 'heading' || next?.type !== 'paragraph') return undefined;
  if (TARGETS_LINE.test(next.raw.trimStart())) return undefined;
  return next;
}

export function recipeIndex(recipes: { source: string; tokens: Token[] }[]): string {
  return recipes.map(({ source, tokens }) => {
    const heading = tokens.find(t => t.type === 'heading');
    const name = (heading?.type === 'heading' ? heading.text : source).replace('Recipe: ', '');
    const label = name.startsWith('app.json') ? name : `${name[0].toUpperCase()}${name.slice(1)}`;
    const lead = recipeLead(tokens)?.raw.trim().replace(/\s+/g, ' ') ?? '';
    return `- [${label}](../../${source}): ${lead}`;
  }).join('\n');
}

export function recipeProblems(title: string, lead?: string, paragraph?: Token): string[] {
  const problems: string[] = [];
  const phrase = title.slice('Recipe: '.length);
  const named = TITLE_NAMES.some(name => phrase.startsWith(name));
  if (!title.startsWith('Recipe: ') || (/^[A-Z](?![A-Z])/.test(phrase) && !named)) {
    problems.push(`"${title}": a recipe's title is "Recipe: " and a phrase in lower case, as "Recipe: a remembered setting"; a name keeps its capital once TITLE_NAMES in tools/recipes.ts lists it`);
  }
  if (lead !== undefined && (lead.length < LEAD_MIN || lead.length > LEAD_MAX)) {
    problems.push(`the paragraph under the title is the page's description: write ${LEAD_MIN} to ${LEAD_MAX} characters that say what the recipe builds (now ${lead.length})`);
  }
  if (paragraph && hasRelativeLink(paragraph)) {
    problems.push('the paragraph under the title is reused on /docs/recipes and cannot contain relative links; move links into a later paragraph');
  }
  return problems;
}
