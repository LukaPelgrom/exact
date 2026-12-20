// Older Bun versions emit different bytes. Import this guard before any other module can run.
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
export function assertBunVersion(running = process.versions.bun, packageManager = JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8')).packageManager, options = {}) {
  const pinned = /^bun@(\d+\.\d+\.\d+)$/.exec(packageManager)?.[1], parts = version => version.split('.').map(Number);
  if (!pinned) throw Error(`packageManager ${JSON.stringify(packageManager)} is not a Bun version; fix: write bun@<major>.<minor>.<patch> in package.json`);
  if (parts(running).reduce((order, n, i) => order || n - parts(pinned)[i], 0) >= 0) return;
  const { windows = process.platform === 'win32', env = process.env, home = (windows && env.USERPROFILE) || env.HOME, argv = process.argv.slice(1) } = options;
  const executable = home && join(home, `.bun-${pinned}`, 'bin', windows ? 'bun.exe' : 'bun');
  if (!executable || !existsSync(executable)) throw Error(`Bun ${running} is older than the pinned Bun ${pinned}; fix: install it from game/GUIDE.md under “Pinned Bun”, then run this command again`);
  const quote = value => `'${windows ? value.replace(/['\u2018-\u201b]/g, '$&$&') : value.replaceAll("'", "'\\''")}'`;
  const command = windows ? `& ${quote(executable)}` : `"$HOME/.bun-${pinned}/bin/bun"`;
  throw Error(`Bun ${running} is older than the pinned Bun ${pinned}; fix: run ${[command, ...argv.map(quote)].join(' ')}`);
}
assertBunVersion();
