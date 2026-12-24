import { expect, test } from 'bun:test';
import { decodePng } from '../../../tools/browser/png.mjs';
import { ogSiteName, site } from '../constants/site.ts';

export function registerDocsRouteTests({ visit, withPage, visitWithTools, headingInView, headTags, headBecomes, getOrigin }) {
  const starsUrl = 'https://api.github.com/repos/expo/exact';
  const starsKey = 'dev.exact.docs:github-stars';

  test('the home page presents the principles, guide cards and agent resources', () => withPage({}, async page => {
    await visit(page, '/docs');
    const principles = page.getByTestId('principles');
    for (const title of ['Agent native', 'Speed is king', 'Platform native']) {
      expect(await principles.getByText(title, { exact: true }).isVisible()).toBe(true);
    }
    const cards = page.getByTestId('explore-grid').getByRole('link');
    expect(await cards.evaluateAll(links => links.map(a => a.pathname))).toEqual([
      '/docs/start', '/docs/start-site', '/docs/learn/contract-for-humans', '/docs/packages', '/docs/learn/testing', '/docs/learn/games',
    ]);
    expect(await page.getByTestId('for-agents').locator('a[href="/docs/agents#markdown-pages"]').isVisible()).toBe(true);
    await page.getByTestId('all-agent-resources').click();
    await page.waitForURL('**/docs/agents');
    expect(await page.getByTestId('toc').isVisible()).toBe(true);
    await page.getByTestId('page-previous').click();
    await page.waitForURL('**/docs/learn/porting-from-mobile');
    await page.getByTestId('page-previous').click();
    await page.waitForURL('**/docs/migrate');
    await page.getByTestId('page-next').click();
    await page.waitForURL('**/docs/learn/porting-from-mobile');
    await page.getByTestId('page-next').click();
    await page.waitForURL('**/docs/agents');
    await page.getByTestId('page-next').click();
    await page.waitForURL('**/docs/agents/contract-card');
    expect(await page.getByTestId('page-next').count()).toBe(0);
    await page.getByTestId('page-previous').click();
    await page.waitForURL('**/docs/agents');
  }));

  test('a chapter opens its guide group and its breadcrumb leads back to the overview', () => withPage({}, async page => {
    await visit(page, '/docs/learn/contract-for-humans/values-and-types#records');
    await headingInView(page, 'h-records');
    expect(await page.getByTestId('crumb-current').innerText()).toBe('Values and types');
    for (const id of ['header-rule', 'updated', 'page-previous', 'page-next', 'edit-page', 'toc-active']) {
      expect(await page.getByTestId(id).isVisible(), id).toBe(true);
    }
    const toggle = page.getByTestId('nav-toggle-contractForHumans');
    const chapter = page.getByTestId('nav-docsLearnContractForHumansValuesAndTypes');
    expect(await chapter.getAttribute('aria-current')).toBe('page');
    await toggle.click();
    expect(await chapter.isVisible()).toBe(false);
    await toggle.click();
    expect(await chapter.isVisible()).toBe(true);
    await page.getByTestId('crumb-Contract: a guide for humans').click();
    await page.waitForURL('**/docs/learn/contract-for-humans');
    expect(await page.getByTestId('nav-contractForHumans').getAttribute('aria-current')).toBe('page');
  }));

  test('phone readers can open search and follow a menu link', () => withPage({ viewport: { width: 390, height: 844 } }, async page => {
    await visit(page, '/docs');
    await page.getByTestId('search-bar').click();
    await page.getByTestId('search-input').waitFor();
    await page.keyboard.press('Escape');
    await page.getByTestId('menu').click();
    expect(await page.getByTestId('menu-tab-reference').isVisible()).toBe(true);
    await page.getByTestId('menu-nav-startHereSite').click();
    await page.waitForURL('**/docs/start-site');
    expect(await page.getByTestId('site-menu').isVisible()).toBe(false);
    expect(await page.getByTestId('page-actions').isVisible()).toBe(true);
  }));

  test('an unknown path suggests related pages', () => withPage({}, async page => {
    await visit(page, '/missing-website');
    await page.getByTestId('not-found').waitFor();
    await page.getByTestId('suggestions').locator('a[href="/docs/start-site"]').waitFor();
  }));

  test('a negative vote offers the page issue link and a positive vote only thanks the reader', () => withPage({}, async page => {
    await visit(page, '/docs/start-site/');
    await page.getByTestId('helpful-yes').click();
    expect(await page.getByTestId('helpful-thanks').innerText()).toBe('Thanks for the feedback.');
    expect(await page.getByTestId('helpful-issue').count()).toBe(0);
    expect(await page.getByTestId('helpful-no').count()).toBe(0);
    await page.reload();
    await page.getByTestId('helpful-no').click();
    const url = new URL(await page.getByTestId('helpful-issue').getAttribute('href'));
    expect(url.searchParams.get('body')).toContain('/docs/start-site');
  }));

  test('the component gallery renders article blocks and opens the linked guide', () => withPage({}, async page => {
    await visit(page, '/dev-components');
    for (const id of ['filetree', 'step-3', 'callout-note', 'callout-tip', 'callout-warning', 'diff-add', 'diff-del', 'image-caption']) {
      expect(await page.getByTestId(id).first().isVisible(), id).toBe(true);
    }
    expect(await page.getByTestId('code-title').allInnerTexts()).toContain('app.json');
    const detail = page.getByText('The plan is baked at build', { exact: false });
    expect(await detail.isVisible()).toBe(false);
    await page.getByTestId('collapsible-details-0').click();
    expect(await detail.isVisible()).toBe(true);
    const tabs = page.getByTestId('terminal');
    expect(await tabs.nth(0).isVisible()).toBe(true);
    expect(await tabs.nth(1).isVisible()).toBe(false);
    await page.getByTestId('tab-tabs-0-1').click();
    expect(await tabs.nth(1).isVisible()).toBe(true);
    expect(await tabs.nth(0).isVisible()).toBe(false);
    await page.getByTestId('image-zoom').click();
    expect(await page.getByTestId('image-dialog').isVisible()).toBe(true);
    await page.getByTestId('image-close').click();
    expect(await page.getByTestId('image-dialog').isVisible()).toBe(false);
    expect(await page.getByTestId('card-Contract for humans').getAttribute('href')).toBe('/docs/learn/contract-for-humans');
    await page.getByTestId('card-Start here').click();
    await page.waitForURL('**/docs/start');
    await page.getByTestId('h-install-exact').waitFor();
  }));

  test('known moved paths redirect to /docs/... with their redirect banner', () => withPage({}, async page => {
    for (const [from, to] of [
      ['/start-here', '/docs/start'],
      ['/start', '/docs/start'],
      ['/recipes/website', '/docs/start-site'],
      ['/docs/recipes/foldables', '/docs/learn/styles#foldables'],
    ]) {
      await visit(page, from);
      await page.getByTestId('redirected').waitFor();
      const { pathname, hash } = new URL(page.url());
      expect([from, pathname + hash]).toEqual([from, to]);
      expect(await page.getByTestId('redirected').innerText()).toContain(from);
      if (hash) await headingInView(page, `h-${hash.slice(1)}`);
    }
  }));

  test('reference bookmarks open the entry in its group and keep the query', () => withPage({}, async page => {
    for (const [guide, anchor, group] of [
      ['cli', 'check', '/check-format-and-fix'],
      ['cli', 'studio-edit', '/studio-scenarios'],
      ['diagnostics', 'sessionno-target', '/sessions'],
      ['compiler-diagnostics', 'type-unknown-name', '/types'],
      ['cli', 'build-for-the-web', ''],
      ['web', 'box-shadows', '/lengths-and-paint'],
    ]) {
      const path = `/docs/reference/${guide}`;
      const suffix = `?source=bookmark#${anchor}`;
      await visit(page, path + suffix);
      const { pathname, search, hash } = new URL(page.url());
      expect(pathname + search + hash).toBe(path + group + suffix);
      await headingInView(page, `h-${anchor}`);
    }
  }));

  test('a bookmark to a section that became a page opens that page and keeps the query', () => withPage({}, async page => {
    for (const [guide, anchor, section] of [
      ['learn/games', '14-a-page', 'a-page'],
      ['learn/games-3d', 'light-a-native-view', 'light-a-native-view'],
      ['modules', 'build-a-widget', 'build-a-widget'],
      ['reference/web', 'refusals', 'refusals'],
    ]) {
      await visit(page, `/docs/${guide}?source=bookmark#${anchor}`);
      await page.waitForURL(`**/docs/${guide}/${section}?source=bookmark`);
      expect(new URL(page.url()).hash).toBe('');
    }
  }));

  test('the migration guide links directly to the command and its place in the contents', () => withPage({}, async page => {
    await visit(page, '/docs/migrate');
    const link = page.getByTestId('article-body').getByRole('link', { name: 'CLI reference' });
    const href = '/docs/reference/cli/set-up-and-develop#migrate';
    expect(await link.getAttribute('href')).toBe(href);
    await link.click();
    await headingInView(page, 'h-migrate');
    expect(await page.locator('#toc-list a').allTextContents()).toEqual(['setup', 'update', 'dev', 'module', 'migrate']);
  }));

  test('WebMCP pageAt resolves old root paths via redirects and serves /docs as a home page', () => withPage({}, async page => {
    const call = await visitWithTools(page);
    const origin = getOrigin();
    expect((await call('get_page_markdown', { path: '/recipes/website', section: 'routes with parameters' })).value).toStartWith('# Build a website\n## Routes with parameters');
    expect((await call('get_page_markdown', { path: `${site.origin || origin}/recipes/website.md`, section: 'routes with parameters' })).value).toStartWith('# Build a website\n## Routes with parameters');
    expect((await call('get_page_markdown', { path: '/docs/recipes/foldables', section: 'foldables' })).value).toStartWith('# Styles, fonts and icons\n## Foldables');
    expect((await call('get_page_markdown', { path: '/docs', section: '' })).value).toStartWith('# Exact Documentation');
    expect(JSON.parse((await call('get_page_info', { path: '/recipes/website' })).value)).toMatchObject({
      path: '/docs/start-site',
      title: 'Build a website',
    });
    expect(JSON.parse((await call('get_page_info', { path: '/docs/recipes/foldables' })).value)).toMatchObject({
      path: '/docs/learn/styles',
      title: 'Styles, fonts and icons',
    });
    expect(JSON.parse((await call('get_page_info', { path: '/docs/' })).value)).toMatchObject({
      path: '/docs',
      title: 'Exact Documentation',
    });
    for (const [given, value, location] of [
      ['/docs', 'Opened /docs.', '/docs'],
      ['/start', 'Opened /docs/start.', '/docs/start'],
      ['/recipes/website#routes-with-parameters', 'Opened /docs/start-site.', '/docs/start-site#routes-with-parameters'],
      [`${site.origin || origin}/recipes/website.md#routes-with-parameters`, 'Opened /docs/start-site.', '/docs/start-site#routes-with-parameters'],
    ]) {
      expect([given, await call('navigate_page', { path: given })]).toMatchObject([given, { outcome: 'ok', value }]);
      await page.waitForURL(origin + location);
      await page.waitForSelector('html[data-boot-ms]');
      await page.waitForFunction(() => window.offered.length === 6);
    }
    await headingInView(page);
  }));

  test('landing GitHub stars load once, remain cached for an hour and stay beside the release', () => withPage({}, async page => {
    const now = new Date('2026-12-17T12:00:00Z');
    await page.clock.setFixedTime(now);
    let requests = 0;
    await page.route(starsUrl, route => route.fulfill({ json: { stargazers_count: 12344 + ++requests } }));
    await visit(page, '/docs');
    expect(requests).toBe(0);
    await visit(page, '/');
    expect(await page.locator('#landing-stars').count()).toBe(1);
    await page.locator('#landing-stars[aria-busy="false"]').waitFor();
    const stars = page.getByRole('link', { name: '12,345 GitHub stars for expo/exact', exact: true });
    expect(await stars.innerText()).toBe('12,345');
    expect(await stars.getAttribute('href')).toBe('https://github.com/expo/exact/stargazers');
    expect(requests).toBe(1);
    expect(await page.evaluate(key => JSON.parse(localStorage.getItem(key)), starsKey)).toEqual({ count: 12345, at: now.getTime() });
    for (const width of [1440, 320]) {
      await page.setViewportSize({ width, height: 900 });
      expect(await stars.evaluate(async link => {
        const icon = link.querySelector('img');
        await icon.decode();
        const count = link.querySelector('#landing-star-count').getBoundingClientRect();
        const release = document.querySelector('[data-testid="placeholder-docs-link"]').getBoundingClientRect();
        const box = link.getBoundingClientRect();
        return {
          iconLoaded: icon.naturalWidth > 0,
          iconBeforeCount: icon.getBoundingClientRect().right <= count.left,
          besideRelease: release.right <= box.left && Math.abs(release.y - box.y) < 1,
          font: getComputedStyle(link).fontSize,
          overflows: document.documentElement.scrollWidth > innerWidth,
        };
      })).toEqual({ iconLoaded: true, iconBeforeCount: true, besideRelease: true, font: '12px', overflows: false });
    }
    await visit(page, '/');
    expect(await stars.innerText()).toBe('12,345');
    expect(requests).toBe(1);
    await page.clock.setFixedTime(new Date(now.getTime() + 3600000));
    await visit(page, '/');
    await page.locator('#landing-stars[aria-busy="false"]').waitFor();
    expect(await page.locator('#landing-star-count').innerText()).toBe('12,346');
    expect(requests).toBe(2);
  }));

  test('landing GitHub stars keep an honest fallback when the request fails or the count is invalid', () => withPage({}, async page => {
    let response;
    let requests = 0;
    await page.route(starsUrl, route => {
      requests++;
      return response ? route.fulfill(response) : route.abort();
    });
    for (response of [null, { status: 403, json: {} }, ...[-1, 1.5, '12345'].map(count => ({ json: { stargazers_count: count } }))]) {
      await visit(page, '/');
      await page.locator('#landing-stars[aria-busy="false"]').waitFor();
      expect(await page.getByRole('link', { name: 'GitHub stars for expo/exact', exact: true }).innerText()).toBe('Star');
      expect(await page.evaluate(key => localStorage.getItem(key), starsKey)).toBeNull();
      expect(await page.getByRole('button', { name: 'Try it', exact: true }).isVisible()).toBe(true);
    }
    expect(requests).toBe(5);
  }));

  test('landing GitHub stars recover from malformed cache and unavailable storage', () => withPage({}, async page => {
    let requests = 0;
    await page.route(starsUrl, route => {
      requests++;
      return route.fulfill({ json: { stargazers_count: 0 } });
    });
    await page.addInitScript(key => { try { localStorage.setItem(key, '{broken'); } catch {} }, starsKey);
    await visit(page, '/');
    await page.locator('#landing-stars[aria-busy="false"]').waitFor();
    expect(await page.locator('#landing-star-count').innerText()).toBe('0');
    await page.addInitScript(() => Object.defineProperty(window, 'localStorage', { get() { throw new Error('Storage denied'); } }));
    await visit(page, '/');
    await page.locator('#landing-stars[aria-busy="false"]').waitFor();
    expect(await page.getByRole('link', { name: '0 GitHub stars for expo/exact', exact: true }).innerText()).toBe('0');
    expect(requests).toBe(2);
  }));

  const chart = page => page.locator('#results tr').evaluateAll(rows =>
    rows.map(row => [row.cells[0].textContent.trim(), row.cells[2].textContent.trim()]));
  const medians = [['Home', '76 ms'], ['Article', '168 ms']];
  const reportPath = '/assets/landing/conduit-current.md';
  const runDetails = [
    'December 17, 2026', 'cb6896b', '15 cold loads per page', 'Chrome 159', 'Apple M4 Pro',
    '40 ms', 'Computed Brotli size', '111,983 bytes',
  ];

  test('landing keeps the dated Conduit results and docs link without JavaScript', () => withPage({ javaScriptEnabled: false }, async page => {
    await visit(page, '/', false);
    expect(await chart(page)).toEqual(medians);
    expect(await page.getByRole('radio').count()).toBe(0);
    const text = await page.locator('.benchmarks').innerText();
    for (const detail of runDetails) expect(text).toContain(detail);
    expect(await page.getByRole('link', { name: 'View the Conduit report' }).getAttribute('href')).toBe(reportPath);
    const report = await page.request.get(new URL(reportPath, page.url()).href);
    expect(report.ok()).toBe(true);
    const reportText = await report.text();
    expect(reportText).toContain('# Exact Conduit measurements');
    expect(reportText).toContain('[Linux samples](conduit-linux.json)');
    const linux = await page.request.get(new URL('conduit-linux.json', report.url()).href);
    expect((await linux.json()).config.compilerRevision).toStartWith('03d4403');
    const samples = await page.request.get(new URL('conduit-current.json', report.url()).href);
    expect((await samples.json()).samples).toHaveLength(66);
    await page.getByRole('link', { name: 'Docs', exact: true }).click();
    await page.getByTestId('home-page').waitFor();
  }));

  test('landing Markdown gives the same LCP measurements, size and report link', async () => {
    const markdown = await Bun.file(new URL('../dist/index.md', import.meta.url)).text();
    for (const detail of runDetails) expect(markdown).toContain(detail);
    expect(markdown).toContain('| Home | 76 ms | 64 ms | 76 ms |');
    expect(markdown).toContain('| Article | 168 ms | 164 ms | 176 ms |');
    expect(markdown).toContain(`[View the Conduit report](${site.origin}${reportPath})`);
  });

  test('landing chart keyboard controls, theme and mobile layout keep the recorded results accessible', () => withPage({
    viewport: { width: 320, height: 800 }, colorScheme: 'dark', reducedMotion: 'reduce',
  }, async page => {
    await visit(page, '/');
    expect(await chart(page)).toEqual(medians);
    await page.getByRole('link', { name: 'Learn more' }).click();
    await page.waitForURL('**/#design-principles');
    await headingInView(page, 'h-design-principles');
    const median = page.getByRole('radio', { name: 'Median' });
    expect(await median.isChecked()).toBe(true);
    const bars = page.locator('#results .bar');
    const homeWidth = await bars.first().evaluate(bar => bar.getBoundingClientRect().width);
    await median.focus();
    await page.keyboard.press('ArrowRight');
    expect(await page.getByRole('radio', { name: 'Minimum' }).isChecked()).toBe(true);
    expect(await chart(page)).toEqual([['Home', '64 ms'], ['Article', '164 ms']]);
    await page.getByRole('radio', { name: 'Maximum' }).check();
    expect(await chart(page)).toEqual([['Home', '76 ms'], ['Article', '176 ms']]);
    const widths = await bars.evaluateAll(bars => bars.map(bar => bar.getBoundingClientRect().width));
    expect(widths[0]).toBeCloseTo(homeWidth, 2);
    expect(widths[1]).toBeGreaterThan(0);
    expect(widths[0] / widths[1]).toBeCloseTo(76 / 176, 2);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  }));

  test('the landing page remembers its theme', () => withPage({ reducedMotion: 'reduce', colorScheme: 'light' }, async page => {
    await visit(page, '/');
    expect(await page.locator('#landing-showcase > :last-child').getAttribute('id')).toBe('landing-footer');
    const toggle = page.getByRole('switch', { name: 'Dark mode' });
    expect(await toggle.getAttribute('aria-checked')).toBe('false');
    await toggle.click();
    await visit(page, '/');
    expect(await toggle.getAttribute('aria-checked')).toBe('true');
    expect(await page.locator('html').getAttribute('data-theme')).toBe('dark');
  }));

  test('the Exact landing page scales its artwork, copies the app prompt with Try it and Docs opens the docs homepage', () => withPage({}, async page => {
    const readHead = () => page.evaluate(() => {
      const canonical = document.querySelector('link[rel="canonical"]')?.getAttribute('href') ?? null;
      const markdown = document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') ?? null;
      const siteName = document.querySelector('meta[property="og:site_name"]')?.getAttribute('content') ?? null;
      const raw = document.querySelector('script[type="application/ld+json"]')?.textContent ?? '';
      const graph = raw ? JSON.parse(raw)['@graph'] ?? [] : [];
      const types = graph.map(node => node['@type']);
      const article = graph.find(node => node['@type'] === 'TechArticle');
      const breadcrumbs = graph.find(node => node['@type'] === 'BreadcrumbList')?.itemListElement?.map(item => item.item) ?? [];
      return { canonical, markdown, siteName, types, articleUrl: article?.url ?? null, breadcrumbs };
    });

    await visit(page, '/');
    await page.getByTestId('root-placeholder').waitFor();
    expect(await page.getByRole('heading', { level: 1, name: 'Exact', exact: true }).count()).toBe(1);
    expect(await page.getByTestId('sidebar-shown').count()).toBe(0);
    expect(await page.evaluate(() => {
      const note = document.querySelector('[data-testid="agent-note"]');
      const box = note?.getBoundingClientRect();
      return {
        ignored: note?.getAttribute('data-markdown-ignore'),
        href: note?.querySelector('a')?.getAttribute('href'),
        hidden: Boolean(box && box.width <= 2 && box.height <= 2),
        overflows: document.documentElement.scrollWidth > window.innerWidth,
      };
    })).toEqual({
      ignored: 'true',
      href: 'https://exact.expo.dev/llms.txt',
      hidden: true,
      overflows: false,
    });
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/`,
      markdown: `${site.origin}/index.md`,
      siteName: ogSiteName('/'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    expect(await page.locator('#landing-header, #landing-platforms, #landing-footer').evaluateAll(elements =>
      elements.map(element => getComputedStyle(element).fontSize)
    )).toEqual(['12px', '12px', '12px']);
    expect(await page.getByRole('group', { name: 'Build for', exact: true }).count()).toBe(1);
    expect(await page.getByText('Build for', { exact: true }).isVisible()).toBe(false);
    const viewport = page.viewportSize();
    for (const width of [viewport.width, 320]) {
      await page.setViewportSize({ width, height: viewport.height });
      const layout = await page.evaluate(() => {
        const box = selector => document.querySelector(selector).getBoundingClientRect();
        const header = box('#landing-header'), intro = box('#landing-intro'), copy = box('#landing-copy');
        const stage = box('#landing-icon-stage'), panel = box('#landing-showcase'), footer = box('#landing-footer');
        const start = box('[data-testid="placeholder-start-link"]'), trial = box('[data-testid="agent-prompt-copy"]');
        const platforms = box('#landing-platforms'), viewport = document.documentElement.clientWidth;
        return {
          viewport, width: stage.width, height: stage.height, copyWidth: copy.width,
          insets: [header.left, viewport - header.right, intro.left, footer.left, viewport - footer.right],
          panelInsets: [panel.left, viewport - panel.right],
          centered: stage.left + stage.width / 2 - viewport / 2,
          lift: panel.top + panel.height / 2 - stage.top - stage.height / 2,
          footerBottom: panel.bottom - footer.bottom,
          belowIntro: panel.top >= intro.bottom,
          platformsInline: Math.abs(platforms.top + platforms.height / 2 - start.top - start.height / 2) < 1,
          platformsBelow: platforms.top >= Math.max(start.bottom, trial.bottom),
          overflows: document.documentElement.scrollWidth > innerWidth,
        };
      });
      const inset = width === 320 ? 24 : 36;
      expect(layout.insets).toEqual([inset, inset, inset, inset, inset]);
      expect(layout.panelInsets).toEqual([0, 0]);
      expect(Math.abs(layout.width - Math.min(522, layout.viewport - inset * 2) * 0.75)).toBeLessThan(1);
      expect(Math.abs(layout.width / layout.height - 1)).toBeLessThan(0.01);
      expect(Math.abs(layout.copyWidth - Math.min(522, layout.viewport - inset * 2))).toBeLessThan(1);
      expect(Math.abs(layout.centered)).toBeLessThan(1);
      expect(Math.abs(layout.lift - 20)).toBeLessThan(1);
      expect(Math.abs(layout.footerBottom - 11)).toBeLessThan(1);
      expect(layout.belowIntro).toBe(true);
      expect(width === 320 ? layout.platformsBelow : layout.platformsInline).toBe(true);
      expect(layout.overflows).toBe(false);

      // The rectangle bounds omit the stroke, which keeps its width in CSS pixels as the grid shrinks.
      const grid = await page.locator('#landing-grid-trace').evaluate(svg => {
        const frame = svg.getBoundingClientRect();
        const outline = svg.querySelector('rect[data-trace-phase="0"]');
        const edge = outline.getBoundingClientRect();
        const bounds = rect => ['x', 'y', 'width', 'height'].map(key => rect[key].baseVal.value);
        return {
          inset: Math.min(edge.top - frame.top, frame.right - edge.right, frame.bottom - edge.bottom, edge.left - frame.left),
          halfStroke: parseFloat(getComputedStyle(outline).strokeWidth) / 2,
          outline: bounds(outline),
          rounded: bounds(svg.querySelector('rect[data-trace-phase="3"]')),
          clip: bounds(svg.querySelector('clipPath rect')),
        };
      });
      expect(grid.inset).toBeGreaterThanOrEqual(grid.halfStroke);
      expect(grid.rounded).toEqual(grid.outline);
      expect(grid.clip).toEqual(grid.outline);
    }
    await page.setViewportSize(viewport);
    const icons = await page.locator('#landing-platforms img, #landing-footer img').evaluateAll(async images => {
      await Promise.all(images.map(image => image.decode()));
      return images.map(image => ({ name: image.alt, loaded: image.naturalWidth > 0, local: new URL(image.currentSrc).origin === location.origin }));
    });
    expect(icons).toEqual(['Web', 'iOS', 'macOS', 'Android', 'Windows', 'Linux', 'Terminal', 'Expo'].map(name => ({ name, loaded: true, local: true })));
    for (const name of ['Web', 'iOS', 'macOS', 'Android', 'Windows', 'Linux', 'Terminal']) {
      const icon = page.getByRole('img', { name, exact: true });
      const target = await icon.getAttribute('aria-controls');
      expect(await page.locator(`#${target}`).getAttribute('role')).toBe('tooltip');
      expect(await page.locator(`#${target}`).textContent()).toBe(name);
    }
    const platforms = page.locator('#landing-platforms');
    for (const [name, trigger] of [['iOS', 'hover'], ['macOS', 'focus']]) {
      const icon = page.getByRole('img', { name, exact: true });
      const tooltip = page.locator(`#${await icon.getAttribute('aria-controls')}`);
      const boxes = [await icon.boundingBox(), await platforms.boundingBox()];
      if (trigger === 'hover') await icon.hover({ position: { x: 1, y: boxes[0].height / 2 } });
      else {
        await page.getByRole('img', { name: 'iOS', exact: true }).focus();
        await page.keyboard.press('Tab');
        expect(await icon.evaluate(element => element === document.activeElement)).toBe(true);
      }
      await tooltip.waitFor({ state: 'visible' });
      expect(await tooltip.innerText()).toBe(name);
      const tooltipBox = await tooltip.boundingBox();
      expect(Math.abs(tooltipBox.x + tooltipBox.width / 2 - boxes[0].x - boxes[0].width / 2)).toBeLessThan(1);
      expect(tooltipBox.y).toBeGreaterThan(boxes[0].y + boxes[0].height);
      expect([await icon.boundingBox(), await platforms.boundingBox()]).toEqual(boxes);
      await page.keyboard.press('Escape');
      await tooltip.waitFor({ state: 'hidden' });
      await page.mouse.move(0, 0);
    }


    const markdown = await Bun.file(new URL('../pages/root.md', import.meta.url)).text();
    const prompt = markdown.match(/^```prompt [^\n]*\n([\s\S]*?)\n```$/m)[1];
    const source = page.getByTestId('agent-prompt').getByTestId('agent-prompt-text');
    const docsMarkdown = await Bun.file(new URL('../pages/home.md', import.meta.url)).text();
    const docsPrompt = docsMarkdown.match(/^```prompt [^\n]*\n([\s\S]*?)\n```$/m)[1];
    expect(prompt).toBe(docsPrompt);
    expect(await source.textContent()).toBe(prompt);
    expect(await source.isVisible()).toBe(false);
    await page.evaluate(() => {
      window.copiedPrompts = [];
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: async text => { window.copiedPrompts.push(text); } } });
    });
    const trial = page.getByRole('button', { name: 'Try it', exact: true });
    const feedback = page.getByTestId('landing-copy-feedback');
    const iconsVisible = () => Promise.all(['landing-copy-icon', 'landing-check-icon'].map(id => page.getByTestId(id).isVisible()));
    expect(await iconsVisible()).toEqual([true, false]);
    const message = page.getByText('prompt copied to clipboard', { exact: true });
    const buttonState = () => trial.evaluate(async button => {
      await Promise.all(button.getAnimations().map(animation => animation.finished));
      const style = getComputedStyle(button), box = button.getBoundingClientRect();
      return {
        label: button.textContent.trim(), bounds: [box.x, box.y, box.width, box.height],
        background: style.backgroundColor, border: style.borderColor, color: style.color,
        outline: style.outlineStyle, shadow: style.boxShadow,
      };
    });
    await trial.hover();
    const beforeCopy = await buttonState();
    expect(beforeCopy.outline).toBe('none');
    await page.clock.install({ time: 0 });
    await page.clock.pauseAt(1000);
    await trial.click();
    await message.waitFor();
    expect(await feedback.getAttribute('role')).toBe('status');
    expect(await feedback.evaluate(element => getComputedStyle(element).opacity)).toBe('1');
    expect(await buttonState()).toEqual(beforeCopy);
    expect(await iconsVisible()).toEqual([false, true]);
    const buttonBox = await trial.boundingBox(), feedbackBox = await feedback.boundingBox();
    expect(Math.abs(feedbackBox.x + feedbackBox.width / 2 - buttonBox.x - buttonBox.width / 2)).toBeLessThan(1);
    expect(feedbackBox.y).toBeGreaterThan(buttonBox.y + buttonBox.height);
    expect(await page.evaluate(() => window.copiedPrompts)).toEqual([prompt]);
    await page.clock.runFor(1500);
    await trial.click();
    expect(await page.evaluate(() => window.copiedPrompts)).toEqual([prompt, prompt]);
    expect(await message.count()).toBe(1);
    await page.clock.runFor(600);
    expect(await message.isVisible()).toBe(true);
    await page.clock.runFor(1400);
    await message.waitFor({ state: 'hidden' });
    expect(await iconsVisible()).toEqual([true, false]);
    await trial.click();
    await message.waitFor();
    await page.keyboard.press('Escape');
    await message.waitFor({ state: 'hidden' });
    expect(await iconsVisible()).toEqual([true, false]);
    await trial.click();
    await message.waitFor();
    await page.locator('#landing-title').click();
    await message.waitFor({ state: 'hidden' });
    expect(await iconsVisible()).toEqual([true, false]);
    expect(await trial.innerText()).toBe('Try it');
    await page.clock.resume();

    expect(await page.getByRole('link', { name: 'Docs', exact: true }).locator('img, svg').count()).toBe(0);
    await page.getByRole('link', { name: 'Docs', exact: true }).click();
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    await page.getByTestId('home-page').waitFor();
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/docs.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/docs`,
      markdown: `${site.origin}/docs.md`,
      siteName: ogSiteName('/docs'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    await page.getByTestId('home-card-startHere').click();
    await page.waitForURL('**/docs/start');
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/docs/start.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/docs/start`,
      markdown: `${site.origin}/docs/start.md`,
      siteName: ogSiteName('/docs/start'),
      types: ['TechArticle', 'BreadcrumbList', 'WebSite', 'Organization'],
      articleUrl: `${site.origin}/docs/start`,
      breadcrumbs: [`${site.origin}/docs`, `${site.origin}/docs/start`],
    });

    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/docs.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/docs`,
      markdown: `${site.origin}/docs.md`,
      siteName: ogSiteName('/docs'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/index.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/`,
      markdown: `${site.origin}/index.md`,
      siteName: ogSiteName('/'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });
  }));

  test('the landing headline overlaps the Docs fade and preserves a selection made during the reveal', () => withPage({
    reducedMotion: 'no-preference', colorScheme: 'light',
  }, async page => {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Animation.enable');
    await cdp.send('Animation.setPlaybackRate', { playbackRate: 0 });
    const headline = page.locator('#landing-copy');
    const advance = ms => page.evaluate(async time => {
      for (const animation of document.getAnimations()) animation.currentTime = time;
      await new Promise(requestAnimationFrame);
      return Number(getComputedStyle(document.querySelector('[data-testid="placeholder-start-link"]')).opacity);
    }, ms);
    for (const width of [1440, 320]) {
      await page.setViewportSize({ width, height: 900 });
      await visit(page, '/');
      const lines = await headline.evaluate(element =>
        Math.round(element.getBoundingClientRect().height / parseFloat(getComputedStyle(element).lineHeight)));
      expect(lines).toBeGreaterThan(1);
      await advance(180);
      const frame = decodePng(await headline.screenshot());
      const painted = (x, y) => frame.data[(y * frame.width + x) * 4] < 240;
      let leading = 0, trailing = 0, below = 0;
      for (let y = 0; y < frame.height; y++) {
        for (let x = 0; x < frame.width; x++) {
          if (!painted(x, y)) continue;
          if (y >= Math.ceil(frame.height / lines)) below++;
          else if (x < frame.width / 3) leading++;
          else if (x > frame.width * 2 / 3) trailing++;
        }
      }
      expect(leading).toBeGreaterThan(20);
      expect([trailing, below]).toEqual([0, 0]);
      const docsStart = 900 + (lines - 1) * 200 - 120;
      expect(await advance(docsStart)).toBe(0);
      expect(await advance(docsStart + 16)).toBeGreaterThan(0);
      await advance(docsStart + 600);
      expect(await headline.evaluate(element => element.getAnimations({ subtree: true }).length)).toBe(0);
    }
    await visit(page, '/');
    await advance(500);
    const box = await headline.boundingBox();
    await page.mouse.move(box.x, box.y + 10);
    await page.mouse.down();
    await page.mouse.move(box.x + 150, box.y + 10, { steps: 4 });
    await page.mouse.up();
    const selected = () => page.evaluate(() => getSelection().toString());
    const text = await selected();
    expect(text).toContain('Exact. Ultra');
    await advance(2000);
    expect(await selected()).toBe(text);
  }));

  test('the landing confirmation clears the platform icons on a phone and stays dismissed after a late copy', () => withPage({
    viewport: { width: 320, height: 700 }, reducedMotion: 'reduce',
  }, async page => {
    await visit(page, '/');
    const trial = page.getByRole('button', { name: 'Try it', exact: true });
    const feedback = page.getByTestId('landing-copy-feedback');
    await page.evaluate(() => {
      window.pending = Promise.withResolvers();
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: () => window.pending.promise } });
    });
    await trial.click();
    await page.keyboard.press('Escape');
    await page.evaluate(async () => {
      window.pending.resolve();
      await new Promise(requestAnimationFrame);
    });
    expect(await feedback.textContent()).toBe('');
    await trial.click();
    await page.getByText('prompt copied to clipboard').waitFor();
    const box = await feedback.boundingBox();
    const icons = await page.locator('#landing-platforms').boundingBox();
    expect(box.y + box.height).toBeLessThanOrEqual(icons.y);
  }));

  test('the landing prompt stays available for manual copying when clipboard access fails', () => withPage({}, async page => {
    await visit(page, '/');
    const source = page.getByTestId('agent-prompt-text');
    const prompt = await source.textContent();
    expect(prompt.length).toBeGreaterThan(0);
    expect(await source.isVisible()).toBe(false);
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: async () => { throw new Error('Clipboard denied'); } } });
      document.execCommand = () => false;
    });
    await page.getByRole('button', { name: 'Try it', exact: true }).click();
    await source.waitFor({ state: 'visible' });
    expect(await page.evaluate(() => getSelection().toString())).toBe(prompt);
    expect(await page.getByTestId('landing-copy-feedback').textContent()).toBe('');
    expect(await page.getByRole('button', { name: 'Try it', exact: true }).isVisible()).toBe(true);
  }));

  test('navigating between / and /docs matches direct-load head tags', () => withPage({}, async page => {
    await visit(page, '/docs');
    const docsHead = await headTags(page);
    await visit(page, '/');
    const rootHead = await headTags(page);
    await page.getByTestId('placeholder-docs-link').click();
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    expect(await headBecomes(page, docsHead)).toEqual(docsHead);
    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    expect(await headBecomes(page, rootHead)).toEqual(rootHead);
  }));
}
