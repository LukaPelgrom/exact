import { marked, type Token } from 'marked';
import type { MarkdownHeading } from '../markdown-sections.ts';
import { plain } from './descriptions.ts';
import { slugger } from './headings.ts';

export function pageMarkdown(tokens: Token[], rewrite: (raw: string) => string, sectionTitle?: string) {
  const content = sectionTitle === undefined ? tokens : tokens.slice(1);
  const body = content.map(token => token.type === 'code' ? token.raw : rewrite(token.raw)).join('');
  return sectionTitle === undefined ? body.trim() : `# ${sectionTitle}\n\n${body.replace(/^(?:[ \t]*\n)+/, '').trimEnd()}`;
}

export function markdownHeadings(markdown: string): MarkdownHeading[] {
  const slug = slugger();
  let offset = 0;
  const headings = marked.lexer(markdown, { gfm: true }).flatMap(token => {
    const start = offset;
    offset += token.raw.length;
    return token.type === 'heading' ? [{ level: token.depth, text: token.text.trim(), id: token.depth === 1 ? '' : slug(plain(token.tokens)), start, headingEnd: offset }] : [];
  });
  return headings.map((heading, i) => ({
    ...heading,
    end: headings.slice(i + 1).find(next => next.level <= heading.level)?.start ?? markdown.length,
  }));
}
