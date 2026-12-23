import { redirects } from '../constants/redirects.ts';

export type Assets = { fetch(request: Request): Promise<Response> };

const markdownPath = (path: string) => (path === '/' ? '/index.md' : path.replace(/(?=#|$)/, '.md'));

export function pageRedirects(pagePaths: readonly string[]): ReadonlyMap<string, string> {
  return new Map([
    ...Object.entries(redirects).flatMap(([from, to]) => [[from, to], [`${from}/`, to], [`${from}.md`, markdownPath(to)]] as const),
    ...pagePaths.filter(path => path !== '/').map(path => [`${path}/`, path] as const),
  ]);
}

export function withRedirects(assets: Assets, targets: ReadonlyMap<string, string>): Assets {
  return {
    async fetch(request) {
      const url = new URL(request.url);
      const to = targets.get(url.pathname);
      if (!to) return assets.fetch(request);
      const target = new URL(to, url);
      const location = `${target.pathname}${url.search}${target.hash}`;
      const headers = new Headers((await assets.fetch(new Request(url, { method: 'HEAD' }))).headers);
      for (const name of ['Cache-Control', 'Content-Length', 'Content-Encoding', 'ETag', 'Last-Modified']) headers.delete(name);
      if (!url.pathname.endsWith('.md')) headers.set('Content-Type', 'text/plain;charset=UTF-8');
      headers.set('Location', location);
      return new Response(request.method === 'HEAD' ? null : `Redirecting to ${location}`, { status: 301, headers });
    },
  };
}
