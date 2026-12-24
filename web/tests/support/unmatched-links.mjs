import {expect, test} from 'bun:test';
import {existsSync} from 'node:fs';
import {join} from 'node:path';

// The browser opens these addresses. No route matches them.
const file = '/files/Q1%20report.pdf';
const lines = name => Array.from({length: 45}, (_, i) =>
  `        text "${name} paragraph ${i}, long enough for a separate document."\n`).join('');

function app(split) {
  // A page splits when its action only passes the address on and it makes no request.
  const [source, resource, address, rows] = split ? ['', '', 'url', ''] : [
    'source load() -> Item[]:\n  origin serving\n  url "/api/items"\n',
    '  resource items = load() as shape Item[] else empty()\n',
    'url == "/legacy" ? "/other" : url',
    `      for item in items key=item.name:
        link item.name href=item.url
      Named(name="Shown", address=to)
      Named(name="Known", address="/other")
      link "Counted" href=to press=count
      link "Window" href=to window="new"
      text "[Moved](/legacy)" markup="markdown"
`,
  ];
  return `type Item = { name: string, url: string }
routes nav:
  home "/"
  other "/other"
${source}component App:
  state to = "/other" persist
  state presses = 0
${resource}  action choose(url: string):
    to = url
    presses = presses + 1
  action count:
    presses = presses + 1
  action follow(url: string):
    nav = push(nav, ${address})
  view:
    column navigationKey=top(nav).id.toString() navigate=follow:
      button "File" press=choose("${file}?page=2#end")
      button "Download" press=choose("${file}?download")
      button "Page" press=choose("/other")
      button "Legacy file" press=choose("/legacy?from=file")
      button "Refused" press=choose("/other?_context=%2Fretired")
      button "Malformed" press=choose("/files/Q1 report.pdf")
      link "Open" href=to
      text \`\${presses}\` testId="presses"
${rows}      if top(nav).name == "home":
        h1 "Home"
${split ? lines('Home') : ''}      if top(nav).name == "other":
        h1 "Other"
${split ? lines('Other') : `component Named(name: string, address: string):
  view:
    link name href=address
`}`;
}

export function unmatchedLinks(build, visit, read) {
  for (const [split, dev] of [[false, false], [false, true], [true, false]]) {
    test(`the browser opens a link that no route matches (split=${split}, dev=${dev})`, async () => {
      const {result, out} = build(`unmatched-${split}-${dev}`, app(split), dev);
      expect(result.exitCode, result.stdout.toString()).toBe(0);
      expect(existsSync(join(out, 'regions'))).toBe(split);
      const documents = [];
      let origin;
      const answer = async path => {
        if (path === '/api/items') {
          return Response.json([
            {name: 'Row page', url: '/other'},
            {name: 'Report', url: file},
            {name: 'Full address', url: origin + file},
          ]);
        }
        if (path === file) return new Response('<h1>File</h1>', {headers: {'content-type': 'text/html'}});
        const published = Bun.file(join(out, path.includes('.') ? path : join(path, 'index.html')));
        return await published.exists() ? new Response(published) : new Response(null, {status: 404});
      };
      await visit(null, async (page, url) => {
        const press = name => page.getByRole('button', {name, exact: true}).click();
        const link = name => page.getByRole('link', {name, exact: true});
        const presses = async count => expect(await read(page, 'presses')).toBe(count);
        const arrive = async (heading, path) => {
          await page.getByRole('heading', {name: heading, exact: true}).waitFor();
          expect(page.url()).toBe(url.origin + path);
        };
        page.on('request', request => {
          if (request.resourceType() === 'document') documents.push(new URL(request.url()).pathname);
        });
        origin = url.origin;
        await page.goto(url.href);
        await press('File');
        await presses('1');
        await link('Open').click();
        await arrive('File', `${file}?page=2#end`);
        expect(documents).toEqual(['/', file]);
        expect(await page.evaluate(() => history.length)).toBe(3);
        await page.goBack();
        await arrive('Home', '/');
        // The address was saved, so the new document starts with it.
        await link('Open').click();
        await arrive('File', `${file}?page=2#end`);
        await page.goBack();
        await press('Download');
        await link('Open').click();
        await arrive('File', `${file}?download`);
        await page.goBack();
        // A route that refuses a parameter and a path with a raw space still end the turn.
        await press('Page');
        await press('Refused');
        await press('Malformed');
        await presses('1');
        documents.length = 0;
        await link('Open').click();
        await arrive('Other', '/other');
        expect(documents).toEqual([]);
        if (split) return;
        await page.goBack();
        await link('Row page').waitFor();
        for (const name of ['Report', 'Full address']) {
          await link(name).click();
          await arrive('File', file);
          await page.goBack();
        }
        await press('File');
        // One link has its address from a component's prop, the other has its own press action.
        for (const name of ['Shown', 'Counted']) {
          await link(name).click();
          await arrive('File', `${file}?page=2#end`);
          await page.goBack();
        }
        const opened = page.waitForEvent('popup');
        await link('Window').click();
        expect((await opened).url()).toBe(`${url.origin}${file}?page=2#end`);
        // The app's own action still gets an address from Markdown, whatever other links hold.
        await press('Legacy file');
        await link('Moved').click();
        await arrive('Other', '/other');
      }, answer);
    }, 60000);
  }
}
