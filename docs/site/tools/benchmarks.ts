import run from '../assets/landing/conduit-current.json';
import { site } from '../constants/site.ts';

const report = '/assets/landing/conduit-current.md';
const reportLabel = 'View the Conduit report';
const { config, environment, provenance, summary } = run;
const pages = [
  { label: 'Home', metric: 'cold-home', ...summary.lcpHomeMs },
  { label: 'Article', metric: 'cold-article', ...summary.lcpArticleMs },
];
const bytes = summary.pageBrotliBytes;
for (const { label, metric, samples, min, median, max } of pages) {
  const values = run.samples.filter(s => s.metric === metric).map(s => s.reading.lcp!.value).sort((a, b) => a - b);
  const middle = (values.length - 1) / 2;
  if (!values.every(v => Number.isFinite(v) && v >= 0) || values.length !== config.samples || samples !== values.length ||
      min !== values[0] || max !== values.at(-1) || median !== (values[Math.floor(middle)] + values[Math.ceil(middle)]) / 2) {
    throw new Error(`The Conduit ${label} LCP summary must match the cold loads in conduit-current.json`);
  }
}
const captures = run.samples.filter(s => s.metric === 'bytes');
const total = captures[0]?.reading.resources?.reduce((sum, resource) => sum + resource.brotliBytes, 0);
if (run.status !== 'complete' || run.failures.length || !config.headless || !/^[a-f0-9]{40}$/.test(provenance.compilerRevision) ||
    !Number.isFinite(provenance.fixture.delayMs) || bytes.samples !== 1 || captures.length !== 1 ||
    !Number.isSafeInteger(bytes.median) || bytes.median <= 0 || bytes.median !== total) {
  throw new Error('Expected a complete Conduit run with one matching response size capture');
}

const date = new Date(run.startedAt).toLocaleDateString('en-US', { dateStyle: 'long', timeZone: 'America/Los_Angeles' });
const revision = `Exact ${provenance.compilerRevision.slice(0, 7)} · ${date}`;
const browser = environment.browser.split('.')[0];
const conditions = `Conduit is a sample publishing app. We measured Largest Contentful Paint (LCP) across ${config.samples} cold loads per page in headless Chrome ${browser} on an ${environment.cpu}. The local API delayed responses by ${provenance.fixture.delayMs} ms.`;
const size = `Computed Brotli size for one cold home load was ${bytes.median.toLocaleString('en-US')} bytes.`;
const otherRun = 'The report includes a separate Linux run from December 23.';
const scale = Math.max(1, ...pages.map(page => page.max));
const rows = pages.map(({ label, median, min, max }) => `
  <tr data-median="${median}" data-min="${min}" data-max="${max}">
    <th scope="row">${label}</th>
    <td aria-hidden="true"><div class="track"><div class="bar" style="--time:${median}"></div></div></td>
    <td>${median} ms</td>
  </tr>`).join('');

export const benchmarkHtml = `
<section class="benchmarks" aria-labelledby="conduit-lab-results">
  <h2 id="conduit-lab-results">Conduit lab results</h2>
  <p class="run">${revision}</p>
  <p>${Bun.escapeHTML(conditions)}</p>
  <div class="metrics" role="radiogroup" aria-label="LCP statistic" data-markdown-ignore="true" hidden>
    <label><input type="radio" name="stat" value="median" checked><span>Median</span></label>
    <label><input type="radio" name="stat" value="min"><span>Minimum</span></label>
    <label><input type="radio" name="stat" value="max"><span>Maximum</span></label>
  </div>
  <table aria-label="Largest Contentful Paint" aria-live="polite" style="--scale:${scale}">
    <colgroup><col class="page-column"><col><col class="time-column"></colgroup>
    <thead><tr><th scope="col" colspan="2">Page</th><th scope="col" id="statistic">Median LCP</th></tr></thead>
    <tbody id="results">${rows}</tbody>
  </table>
  <p class="benchmark-note">${size} ${otherRun} <a href="${report}">${reportLabel}</a></p>
</section>`;

export const benchmarkMarkdown = [
  '## Conduit lab results',
  revision,
  conditions,
  [
    '| Page | Median LCP | Minimum LCP | Maximum LCP |',
    '| --- | ---: | ---: | ---: |',
    ...pages.map(p => `| ${p.label} | ${p.median} ms | ${p.min} ms | ${p.max} ms |`),
  ].join('\n'),
  `${size} ${otherRun} [${reportLabel}](${site.origin}${report})`,
].join('\n\n');
