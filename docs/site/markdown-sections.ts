import { archivedNotice } from './constants/versions.ts';
import { headingSlug } from './tools/descriptions.ts';

export type MarkdownHeading = { level: number; text: string; id: string; start: number; headingEnd: number; end: number };
export type MovedHeading = { path: string; fragment: string };

export type PageInfo = {
  path: string;
  title: string;
  description: string;
  modificationDate: string;
  headings: MarkdownHeading[];
  moved?: Record<string, MovedHeading>;
  digest: string;
};

export function pageDetails({ path, title, description, modificationDate, headings }: PageInfo) {
  return JSON.stringify({
    path, title, description, modificationDate,
    headings: headings.map(({ level, text, id }) => ({ level, text, section: id || undefined })),
  });
}

const plain = (heading: string) => heading.replaceAll('`', '').replace(/\s+/g, ' ').trim().toLowerCase();

function sectionSlug(section: string): string {
  let decoded = section;
  try {
    decoded = decodeURIComponent(section);
  } catch {
    // Heading text can contain a literal percent sign.
  }
  return decoded.trim().replace(/^#\s*/, '');
}

export function movedTarget(moved: Record<string, MovedHeading> | undefined, section: string): MovedHeading | undefined {
  if (!moved) return undefined;
  const slug = sectionSlug(section);
  if (!slug) return undefined;
  if (Object.hasOwn(moved, slug)) return moved[slug];
  const key = headingSlug(slug, '');
  return key && Object.hasOwn(moved, key) ? moved[key] : undefined;
}

export function sectionsOf(markdown: string, headings: MarkdownHeading[], section: string): string {
  const slug = sectionSlug(section);
  if (!slug) return '';
  const byId = headings.find(heading => heading.id && heading.id === slug);
  const name = plain(slug);
  return headings.flatMap((heading, index) => {
    if (byId ? heading !== byId : plain(heading.text) !== name) return [];
    const parents: string[] = [];
    let level = heading.level;
    for (let i = index - 1; i >= 0 && level > 1; i--) {
      const earlier = headings[i];
      if (earlier.level >= level) continue;
      parents.unshift(markdown.slice(earlier.start, earlier.headingEnd).trimEnd());
      level = earlier.level;
    }
    return [[...parents, markdown.slice(heading.start, heading.end)].join('\n').trimEnd()];
  }).join('\n\n');
}

type Page = { path: string; route: string };
type ReadText = (url: string, cache?: RequestCache) => Promise<string>;

export async function readPageMarkdown(
  { path, route }: Page,
  section: string,
  origin: string,
  textAt: ReadText,
  pageAt?: (path: string) => Promise<Page>,
): Promise<string> {
  const banner = archivedNotice(path, origin);
  const url = `/assets/markdown/${route}.md`;
  if (!section) return banner + (await textAt(url));
  for (const cache of ['default', 'reload'] as const) {
    const info: PageInfo = JSON.parse(await textAt(`/assets/markdown/tools/${route}.json`, cache));
    const markdown = await textAt(url, cache);
    const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(markdown));
    const hex = Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
    if (hex !== info.digest) continue;
    const found = sectionsOf(markdown, info.headings, section);
    if (found) return banner + found;
    if (pageAt) {
      const target = movedTarget(info.moved, section);
      if (target) {
        const dest = await pageAt(target.path);
        if (!target.fragment) return archivedNotice(dest.path, origin) + (await textAt(`/assets/markdown/${dest.route}.md`, cache));
        // A bookmark names its final destination. Do not follow a second move.
        return readPageMarkdown(dest, target.fragment, origin, textAt);
      }
    }
    throw new Error(`No heading on ${path} is "${section}". get_page_info returns the headings of a page.`);
  }
  throw new Error(`The Markdown for ${path} changed while it was being read. Try again.`);
}
