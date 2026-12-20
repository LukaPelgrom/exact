import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';

// The undeclared fixtures on main, by relative path and file contents.
const original = {
  'small-release': 'c98e52f9e2519647882a271d0d3abe4b6f19ea0d899f2a4a51359a968cb15464',
  'small-dev': '3a5abaf5b2f3143ea851fbfb0571e3d4c89fe19c166cca0de5d80b470e3f3176',
  'tx-release': 'd94f9347d3de91156c3f7b860370fdff36633e88cd802f24a17bf828a3175e2c',
  'tx-dev': '0e46f101a81421f594db2bbb24e8e32034810e891f3feb33f11abda50053f413',
  'routed-release': '677f8e8fe821ccd2e4e19df61a8e8e4d1ea74eab32e1f62061c237d4dd35b461',
  'routed-dev': '0880b8f02d2d30f766e9771d1d750c9052b553ba704c9cbf541250e25a8226c8',
};

function files(out) {
  const paths = readdirSync(out, {recursive: true}).filter(p => statSync(join(out, p)).isFile());
  return paths.map(p => p.replaceAll('\\', '/')).sort().map(p => [p, readFileSync(join(out, p), 'utf8')]);
}

function literal(field) {
  return '"' + field.split('').map(c => '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0')).join('') + '"';
}

function checkFields(site, baseline, field) {
  const count = (s, needle) => s.split(needle).length - 1;
  const role = name => name.replace(/^regions\/[^/]+\.js$/, 'regions/script.js');
  assert.equal(site.length, baseline.length);
  let tables = 0;
  for (const [i, [path, text]] of site.entries()) {
    const [name, plain] = baseline[i];
    // A deferred script's filename includes the hash of its contents.
    assert.equal(role(path), role(name));
    // HTML already contains closing script tags. Runtime hooks can also occur in their own right.
    const expected = count(text, 'const refusalFields=');
    const check = sample => {
      assert.equal(count(sample, field), count(plain, field), path + ' ' + field);
      assert.equal(count(sample, literal(field)), expected, path + ' ' + field);
    };
    check(text);
    if (field === 'error' && expected) {
      assert.throws(() => check(text.replace(literal(field), '"error"')), assert.AssertionError);
    }
    tables += expected;
  }
  assert(tables > 0);
}

const {browser} = await suiteBrowser();
async function observe(out, field) {
  const page = await browser.newPage();
  const errors = [], requests = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.route('https://app.example/**', route => {
    const path = new URL(route.request().url()).pathname;
    return route.fulfill({path: join(out, path === '/' ? 'index.html' : path)});
  });
  await page.route('https://delivery.example/**', route => {
    requests.push([route.request().method(), route.request().url()]);
    return route.fulfill({status: 404, headers: {'Access-Control-Allow-Origin': '*'}, json: {[field || 'reason']: 'x'}});
  });
  await page.goto('https://app.example/');
  await page.waitForFunction(() => document.querySelector('[data-testid=why]')?.innerText === 'x|x');
  assert.deepEqual(errors, []);
  assert.deepEqual(requests, [['GET', 'https://delivery.example/inventory']]);
  await page.context().close();
}

try {
  let baseline;
  for (const {build, out, field} of JSON.parse(readFileSync(process.argv[2]))) {
    const site = files(out);
    if (!field) {
      baseline = site;
      const hash = createHash('sha256');
      for (const [name, text] of site) hash.update(name + '\0').update(text);
      assert.equal(hash.digest('hex'), original[build], build);
    } else {
      checkFields(site, baseline, field);
    }
    await observe(out, field);
    console.log(build, JSON.stringify(field), site.length, '1 GET, x|x');
  }
} finally {
  await browser.close();
}
