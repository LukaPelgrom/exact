import { proseLines } from '../markdown-fences.ts';

export const PUBLISHED_BANNER =
  '<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->';

const LEADING_BANNERS = /^(?:<!--\s*Published on exact\.expo\.dev\b[^\r\n]*?-->[ \t]*(?:\r?\n)+)+/;

export function stripPublishedBanner(markdown: string): string {
  return markdown.replace(LEADING_BANNERS, '');
}

export function hasPublishedBanner(markdown: string): boolean {
  return LEADING_BANNERS.test(markdown);
}

export const AUTO_GENERATED_MAIN_SOURCES = new Set([
  '@main/cli/REFERENCE.md',
  '@main/diag/REFERENCE.md',
  '@main/contract/reference/CARD.md',
  '@main/contract/reference/DIAGNOSTICS.md',
]);

export const APPROVED_EXAMPLE_READMES = new Set(['@main/apps/stocktake/README.md']);

export type HygieneProblemKind =
  | 'todo-checkbox'
  | 'llp-citation'
  | 'internal-tracker-link'
  | 'internal-harness'
  | 'internal-rust-line-link';

export type HygieneProblem = {
  kind: HygieneProblemKind;
  line: number;
  snippet: string;
};

const TODO_CHECKBOX = /^(?:\s*>)*\s*(?:[-*+]|\d{1,9}[.)])\s+\[\s\]/;
const LLP_CITATION = /\bLLP(?:\s+|-)\d+\b/i;
const LLP_PATH = /(?:^|[\s(`<"'])(?:\.{0,2}\/|(?:[\w.-]+\/)+\.\.\/)?llp\//i;
const LLP_URL = /\b(?:github\.com|raw\.githubusercontent\.com)\/expo\/exact\/(?:[^)\s"']+\/)?llp\//i;
const INTERNAL_TRACKER_LINK = /(?:^|[\s(`"'])(?:\.\.\/)*issues\/[^\s)'"]+\.md\b|\bdiary\.md\b|\bissues\.md\b/;
const INTERNAL_HARNESS =
  /\bEXACT_BLESS\b|\bcensus_tests\b|\bpieces\.toml\b|\bowners\.toml\b|\bscripts\/gate\b|\bscripts\/queue\b|\bcargo test -p exact-/;
const INTERNAL_RUST_LINE_LINK = /\]\([^)]*\.rs#L\d+[^)]*\)/;
const HEADING_BOUNDARY = /^#{1,3}\s/;
const CLI_GOVERNS_HEADING = /^###\s+`governs`\s*$/;
const DIAG_GOVERNS_HEADING = /^###\s+`governs\.[^`]+`\s*$/;

export function validatePublishedNavSource(source: string): string | null {
  if (source.startsWith('@main/') && /(?:^|\/)README\.md$/i.test(source) && !APPROVED_EXAMPLE_READMES.has(source)) {
    return `${source}: do not publish a crate or app README.md directly on exact.expo.dev. Move user-facing docs into a dedicated guide or docs/site/pages/.`;
  }
  return null;
}

export function findHygieneProblems(markdown: string, source: string): HygieneProblem[] {
  const body = stripPublishedBanner(markdown);
  const removed = markdown.slice(0, markdown.length - body.length);
  const bannerLines = removed ? removed.split(/\r?\n/).length - 1 : 0;
  const lines = body.split(/\r?\n/);
  const proseIndexSet = new Set(proseLines(lines).indices);
  const problems: HygieneProblem[] = [];
  let inGovernsSection = false;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const lineNumber = i + 1 + bannerLines;
    const snippet = line.trim().slice(0, 120);
    const isProse = proseIndexSet.has(i);

    if (isProse && HEADING_BOUNDARY.test(line)) {
      if (source === '@main/cli/REFERENCE.md') {
        inGovernsSection = CLI_GOVERNS_HEADING.test(line);
      } else if (source === '@main/diag/REFERENCE.md') {
        inGovernsSection = DIAG_GOVERNS_HEADING.test(line);
      }
    }

    if (isProse && TODO_CHECKBOX.test(line)) {
      problems.push({ kind: 'todo-checkbox', line: lineNumber, snippet });
    }
    if (inGovernsSection) continue;

    const compilerReport =
      !isProse &&
      ((source === '@main/contract/reference/DIAGNOSTICS.md' && /^(?:\d+:\d+ )?\[[\w-]+\] /.test(line)) ||
        (source === '@main/diag/REFERENCE.md' && /^ {4}\[[\w-]+\] /.test(line)));
    const wrappedCitation = /\bLLP\s*$/i.test(line) && /^\s*\d+\b/.test(lines[i + 1] ?? '');
    if (!compilerReport && (LLP_CITATION.test(line) || wrappedCitation || LLP_PATH.test(line) || LLP_URL.test(line))) {
      problems.push({ kind: 'llp-citation', line: lineNumber, snippet });
    }
    if (INTERNAL_TRACKER_LINK.test(line)) {
      problems.push({ kind: 'internal-tracker-link', line: lineNumber, snippet });
    }
    if (INTERNAL_HARNESS.test(line)) {
      problems.push({ kind: 'internal-harness', line: lineNumber, snippet });
    }
    if (INTERNAL_RUST_LINE_LINK.test(line)) {
      problems.push({ kind: 'internal-rust-line-link', line: lineNumber, snippet });
    }
  }

  return problems;
}
