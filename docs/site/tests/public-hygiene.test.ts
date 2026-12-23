import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { isBuiltin } from 'node:module';
import { join, resolve } from 'node:path';
import { sections } from '../constants/navigation.ts';
import citations from './llp-citations.json';
import {
  AUTO_GENERATED_MAIN_SOURCES,
  PUBLISHED_BANNER,
  findHygieneProblems,
  hasPublishedBanner,
  stripPublishedBanner,
  validatePublishedNavSource,
} from '../tools/public-hygiene.ts';

const SITE = resolve(import.meta.dir, '..');
const DOCS = resolve(SITE, '..');
const REPO = resolve(DOCS, '..');

function resolveNavFile(source: string): string {
  return source.startsWith('@main/') ? join(REPO, source.slice(6)) : join(DOCS, source);
}

test('the hygiene gate only needs local files and Bun built-ins', async () => {
  const { metafile } = await Bun.build({
    entrypoints: [import.meta.path],
    target: 'bun',
    packages: 'external',
    metafile: true,
  });
  const imports = Object.values(metafile.inputs).flatMap(input => input.imports);
  const packages = imports.filter(entry => entry.external && !isBuiltin(entry.path));
  expect(packages.map(entry => entry.path)).toEqual([]);
});

describe('public-hygiene helpers', () => {
  test('strips and detects the published banner without touching the heading', () => {
    const withBanner = `${PUBLISHED_BANNER}\n\n# Guide title\n\nBody text.\n`;
    expect(hasPublishedBanner(withBanner)).toBe(true);
    expect(stripPublishedBanner(withBanner)).toBe('# Guide title\n\nBody text.\n');

    const withCrlf = `${PUBLISHED_BANNER}\r\n\r\n# Guide title\r\n`;
    expect(hasPublishedBanner(withCrlf)).toBe(true);
    expect(stripPublishedBanner(withCrlf)).toBe('# Guide title\r\n');
    expect(stripPublishedBanner(`${PUBLISHED_BANNER}\n${withCrlf}`)).toBe('# Guide title\r\n');

    const plain = '# Guide title\n\nBody text.\n';
    expect(hasPublishedBanner(plain)).toBe(false);
    expect(stripPublishedBanner(plain)).toBe(plain);

    const unclosed = '<!-- Published on exact.expo.dev. Typo ->\n\n# Guide title\n\n- [ ] Hidden\n<!-- later -->\n';
    expect(hasPublishedBanner(unclosed)).toBe(false);
    expect(stripPublishedBanner(unclosed)).toBe(unclosed);
    expect(findHygieneProblems(unclosed, '@main/web/EXAMPLE.md').map(p => p.kind)).toEqual(['todo-checkbox']);
  });

  test('rejects newly added crate or app README files while allowing dedicated guides', () => {
    expect(validatePublishedNavSource('@main/web/AUTHORING.md')).toBeNull();
    expect(validatePublishedNavSource('@main/modules/PACKAGES.md')).toBeNull();
    expect(validatePublishedNavSource('site/pages/start.md')).toBeNull();
    expect(validatePublishedNavSource('@main/apps/stocktake/README.md')).toBeNull();
    expect(validatePublishedNavSource('@main/web/README.md')).toContain('do not publish a crate or app README.md');
    expect(validatePublishedNavSource('@main/apps/notes/README.md')).toContain('do not publish a crate or app README.md');
    expect(validatePublishedNavSource('@main/apps/frame/README.md')).toContain('do not publish a crate or app README.md');
    expect(validatePublishedNavSource('@main/host/windows/README.md')).toContain('do not publish a crate or app README.md');
  });

  test('catches internal checklists, LLPs, tracker files, harness commands, and Rust line links', () => {
    const internalIssuePath = ['..', 'issues', '20261217-internal-note.md'].join('/');
    const internalDiaryFile = ['diary', 'md'].join('.');
    const externalIssueUrl = ['https://example.com', 'org', 'repo', 'issues', '42'].join('/');
    const sample = [
      PUBLISHED_BANNER,
      '',
      '# Example guide',
      '',
      '- [ ] Finish porting the widget host',
      '+ [ ] Plus bullet task',
      '1. [ ] Numbered task',
      '2) [ ] Parenthesized task',
      '> - [ ] Blockquoted task',
      '```md',
      '- [ ] Example task inside a fenced code block stays allowed',
      '```',
      'See LLP 1183.007 for the internal design record.',
      `Tracked in [the open note](${internalIssuePath}) and ${internalDiaryFile}.`,
      `External tracker links like ${externalIssueUrl} are fine.`,
      'Run `EXACT_BLESS=1 cargo test -p exact-static-web` after merging.',
      'Implementation lives in [modules.rs](src/modules.rs#L10-L25).',
    ].join('\n');

    const problems = findHygieneProblems(sample, '@main/web/EXAMPLE.md');
    expect(problems.map(p => [p.kind, p.line])).toEqual([
      ['todo-checkbox', 5],
      ['todo-checkbox', 6],
      ['todo-checkbox', 7],
      ['todo-checkbox', 8],
      ['todo-checkbox', 9],
      ['llp-citation', 13],
      ['internal-tracker-link', 14],
      ['internal-harness', 16],
      ['internal-rust-line-link', 17],
    ]);
  });

  test('guides and tool output agree on which design references are internal', () => {
    for (const [text, internal] of citations as [string, boolean][]) {
      const problems = findHygieneProblems(text, '@main/game/GUIDE.md');
      expect(problems.map(p => p.kind), text).toEqual(internal ? ['llp-citation'] : []);
    }
  });

  test('CLI reference exempts only the governs section and cannot be bypassed from fenced code', () => {
    const generated = [
      '# exact: command reference',
      '',
      '## Help and feedback',
      '',
      '### `governs`',
      '',
      'Reads `llp/` and `owners.toml` (LLP 1172.025 B3).',
      '',
      '- [ ] Stray task inside governs',
      '',
      '### `fmt`',
      '',
      '```text',
      '### `governs`',
      'Formats files (LLP 1209.009 D3).',
      'Run EXACT_BLESS.',
      '```',
    ].join('\n');
    expect(findHygieneProblems(generated, '@main/cli/REFERENCE.md').map(p => [p.kind, p.line])).toEqual([
      ['todo-checkbox', 9],
      ['llp-citation', 15],
      ['internal-harness', 16],
    ]);
  });

  test('diagnostic reference exempts governs.* sections and indented compiler reports, checking other rules', () => {
    const generated = [
      '# Diagnostic reference',
      '',
      '## Command line',
      '',
      '### `governs.ungoverned`',
      '',
      '```text',
      '# LLP 1177: exact3',
      'Uses `owners.toml` and `llp/AGENTS.md` (LLP 1172.025 B3).',
      '```',
      '',
      '### `check.finding`',
      '',
      '```text',
      'Reports compiler findings (LLP 1223.003 D2).',
      'Its record:',
      '  error[check.finding] finding: error',
      '    [lower-unknown-attr] message (LLP 1005 §3)',
      '```',
    ].join('\n');
    expect(findHygieneProblems(generated, '@main/diag/REFERENCE.md').map(p => [p.kind, p.line])).toEqual([
      ['llp-citation', 15],
    ]);
  });

  test('the compiler reference allows design citations in reports and checks the surrounding guide', () => {
    const page = [
      'See LLP 1024.',
      '```text',
      '3:57 [lower-native-attr] message (LLP 1024 D1)',
      '```',
      'Run EXACT_BLESS.',
      '```contract',
      '// LLP 1024',
      '```',
    ].join('\n');
    expect(findHygieneProblems(page, '@main/contract/reference/DIAGNOSTICS.md').map(p => [p.kind, p.line])).toEqual([
      ['llp-citation', 1],
      ['internal-harness', 5],
      ['llp-citation', 7],
    ]);
  });
});

describe('published Exact Docs hygiene', () => {
  const publishedPages = sections.flatMap(section => section.pages).filter(page => !page.hidden);

  test('the iOS guide prepares the Simulator catalogue before the first standalone build', () => {
    const lines = readFileSync(join(SITE, 'pages/platforms/ios.md'), 'utf8').split(/\r?\n/);
    const tool = 'cargo run --locked -p exact-apple-tool --';
    const prebuild = lines.indexOf(`${tool} prebuild simulator`);
    const build = lines.findIndex(line => line.startsWith(`${tool} build simulator --app `) && line.endsWith(' development'));
    expect(prebuild).toBeGreaterThanOrEqual(0);
    expect(build).toBeGreaterThan(prebuild);
  });

  test('no new crate or app README.md files are added to navigation.ts', () => {
    const violations = publishedPages
      .map(page => validatePublishedNavSource(page.source))
      .filter((msg): msg is string => msg !== null);
    expect(violations).toEqual([]);
  });

  test('every hand-authored @main/ guide carries the top published-on-exact.expo.dev notice banner', () => {
    const missing = publishedPages
      .filter(page => page.source.startsWith('@main/') && !AUTO_GENERATED_MAIN_SOURCES.has(page.source))
      .filter(page => !hasPublishedBanner(readFileSync(resolveNavFile(page.source), 'utf8')))
      .map(page => `${page.source} (${page.path}): missing top banner "${PUBLISHED_BANNER}"`);
    expect(missing).toEqual([]);
  });

  test('no published Exact Docs page introduces internal engineering notes', () => {
    const failures: string[] = [];
    for (const page of publishedPages) {
      const content = readFileSync(resolveNavFile(page.source), 'utf8');
      const problems = findHygieneProblems(content, page.source);
      if (problems.length) {
        const details = problems.map(p => `  L${p.line} ${p.kind}: ${p.snippet}`).join('\n');
        failures.push(
          `${page.source} (${page.path}): introduced internal engineering note(s). Move contributor notes, LLPs, and checklists to README.md or issues/.\n${details}`,
        );
      }
    }
    expect(failures).toEqual([]);
  });
});
