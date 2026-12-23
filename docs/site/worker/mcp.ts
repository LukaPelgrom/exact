import { redirects } from '../constants/redirects.ts';
import { site } from '../constants/site.ts';
import { archivedNotice, resolveArchivedIndexAlias, resolveLatestAlias } from '../constants/versions.ts';
import { movedTarget, pageDetails, type PageInfo, sectionsOf } from '../markdown-sections.ts';
import type { Assets } from './redirects.ts';
import { bodyWithin, edgeCache, hitTitle, MAX_BODY_BYTES, MAX_QUERY_LENGTH, normalized, searchIndex, type Wait } from './ask.ts';

export const MCP_PATH = '/mcp';
export const SERVER_CARD_PATH = `${MCP_PATH}/server-card`;

const MODERN_VERSION = '2026-07-28';
const LEGACY_VERSIONS = ['2025-11-25', '2025-06-18', '2025-03-26'];
const SUPPORTED_VERSIONS = [MODERN_VERSION, ...LEGACY_VERSIONS];
const PROTOCOL_VERSION_KEY = 'io.modelcontextprotocol/protocolVersion';
const CLIENT_CAPABILITIES_KEY = 'io.modelcontextprotocol/clientCapabilities';
const SERVER_INFO_KEY = 'io.modelcontextprotocol/serverInfo';
const PARSE_ERROR = -32700;
const INVALID_REQUEST = -32600;
const METHOD_NOT_FOUND = -32601;
const INVALID_PARAMS = -32602;
const INTERNAL_ERROR = -32603;
const HEADER_MISMATCH = -32020;
const UNSUPPORTED_PROTOCOL_VERSION = -32022;
// 2025-03-26 lets a client batch messages; a batch is answered one message at a time, up to this many.
const MAX_BATCH = 10;
// The body field each method's Mcp-Name header mirrors (2026-07-28).
const NAMED: Record<string, string> = { 'tools/call': 'name', 'prompts/get': 'name', 'resources/read': 'uri' };
const LIST_TTL_MS = 3_600_000;
const SEARCH_KEPT = 'public, max-age=300';
const JSON_TYPE = 'application/json; charset=utf-8';
const ENDPOINT_HEADERS = {
  'X-Robots-Tag': 'noindex',
  'Access-Control-Allow-Origin': '*',
  'Access-Control-Allow-Methods': 'POST, OPTIONS',
  'Access-Control-Allow-Headers': 'Content-Type, Accept, MCP-Protocol-Version, Mcp-Method, Mcp-Name',
};
const CARD_HEADERS = {
  'X-Robots-Tag': 'noindex',
  'Access-Control-Allow-Origin': '*',
  'Access-Control-Allow-Methods': 'GET',
  'Access-Control-Allow-Headers': 'Content-Type, If-None-Match',
  'Access-Control-Expose-Headers': 'ETag',
};

// tools/pages.ts sets the version to the date and commit the site was built from.
export const SERVER = {
  name: 'dev.expo.exact/docs',
  title: site.name,
  version: process.env.SITE_VERSION ?? '0.0.0',
  description: 'Search the Exact docs, read a page or one of its sections as Markdown, and list every page.',
};
const INSTRUCTIONS =
  'Answers questions about Exact, the agent-native, all-platform app framework from Expo. Find pages with search_docs, then read one with get_page_markdown. To read part of a long page, get its headings from get_page_info and pass one as section. list_sections lists the pages of a sidebar section, and get_site_overview returns llms.txt, which lists every page. Before writing an Exact app, read /docs/start-site for a website or /docs/start for any other app. /docs/agents/contract-card has every Contract function, tag and test step on one page.';
const CAPABILITIES = { tools: {} };
const READ_ONLY = { readOnlyHint: true, destructiveHint: false, idempotentHint: true, openWorldHint: false };

type Context = { origin: string; assets: Assets; paths: ReadonlySet<string>; wait?: Wait };
type Params = Record<string, unknown>;
type Message = { jsonrpc: '2.0'; id?: string | number; method: string; params?: Params };
type Answer = { status: number; body?: object };
type SiteData = {
  pages: { path: string; route: string }[];
  tabs: { id: string }[];
  groups: { title: string; tab: string; items: { title: string; href: string; route: string; parent: string }[] }[];
};
type Tool = {
  name: string;
  title: string;
  description: string;
  inputSchema: Record<string, unknown>;
  annotations: Record<string, unknown>;
  answer(args: Params, context: Context): Promise<string>;
};

class RpcError extends Error {
  status: number;
  code: number;
  data?: object;
  constructor(status: number, code: number, message: string, data?: object) {
    super(message);
    this.status = status;
    this.code = code;
    this.data = data;
  }
}

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);

const isMessage = (value: unknown): value is Message =>
  isObject(value) &&
  value.jsonrpc === '2.0' &&
  typeof value.method === 'string' &&
  (value.id === undefined || typeof value.id === 'string' || Number.isInteger(value.id)) &&
  (value.params === undefined || isObject(value.params));

function parsedJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

function decodedHeader(value: string) {
  const encoded = /^=\?base64\?(.*)\?=$/.exec(value)?.[1];
  if (encoded === undefined) return value;
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(Uint8Array.from(atob(encoded), c => c.charCodeAt(0)));
  } catch {
    return null;
  }
}

const serverInfo = (origin: string) => ({ ...SERVER, websiteUrl: `${origin}/docs/agents` });

const serverCard = (origin: string) => ({
  $schema: 'https://static.modelcontextprotocol.io/schemas/v1/server-card.schema.json',
  ...serverInfo(origin),
  repository: { url: 'https://github.com/expo/exact', source: 'github', subfolder: 'docs/site' },
  remotes: [{ type: 'streamable-http', url: `${origin}${MCP_PATH}`, supportedProtocolVersions: SUPPORTED_VERSIONS }],
});

// The sections for a query stay in Cloudflare's cache for five minutes, as an /ask answer does.
async function searchSections(query: string, limit: number, { origin, wait }: Context) {
  const key = new Request(`${origin}${MCP_PATH}?${new URLSearchParams({ search: query, limit: String(limit) })}`);
  const cache = edgeCache();
  const kept = await cache.match(key);
  if (kept) return await kept.text();
  const hits = await searchIndex(query, limit, 'lastWords', ['hierarchy', 'url']).catch(() => {
    throw new Error('The documentation search is unavailable. Try again later.');
  });
  const sections = JSON.stringify(hits.map(hit => {
    const url = new URL(hit.url);
    return { title: hitTitle(hit), path: `${url.pathname}${url.hash}`, url: hit.url };
  }));
  const stored = cache.put(key, new Response(sections, { headers: { 'Cache-Control': SEARCH_KEPT } }));
  if (wait) wait.waitUntil(stored);
  else await stored;
  return sections;
}

async function textAt({ assets, origin }: Context, path: string) {
  const response = await assets.fetch(new Request(new URL(path, origin)));
  if (!response.ok) throw new Error(`${path} answered ${response.status}. Try again later.`);
  return await response.text();
}

function pagePath(given: string, { origin, paths }: Context) {
  const url = (given.startsWith('/') || /^https?:\/\//i.test(given)) && URL.canParse(given, origin) ? new URL(given, origin) : null;
  if (!url || ![origin, site.origin].includes(url.origin)) throw new Error(`path must start with "/", such as /docs/start-site, or be a URL of these docs.`);
  const named = url.pathname.replace(/\/index\.html$/, '/').replace(/\.(html|md)$/, '');
  let end = named.length;
  while (end > 1 && named[end - 1] === '/') end--;
  const asked = named.slice(0, end);
  const aliased = resolveLatestAlias(asked) ?? resolveArchivedIndexAlias(asked) ?? asked;
  const page = redirects[aliased]?.split('#')[0] ?? (aliased === '/index' ? '/' : aliased);
  if (!paths.has(page)) throw new Error('No page is at that path. search_docs and get_site_overview give the paths of the pages.');
  return page;
}

const siteData = async (context: Context): Promise<SiteData> => JSON.parse(await textAt(context, '/assets/content/site-data.json'));

const pageInfo = async (context: Context, route: string): Promise<PageInfo> => JSON.parse(await textAt(context, `/assets/markdown/tools/${route}.json`));

function pageRoute(page: string, { pages }: SiteData) {
  const entry = pages.find(({ path }) => path === page);
  if (!entry) throw new Error('The headings of that page are unavailable. Read the whole page with get_page_markdown.');
  return entry.route;
}

async function sectionMarkdown(context: Context, page: string, section: string) {
  const data = await siteData(context);
  const route = pageRoute(page, data);
  const [{ headings, moved }, markdown] = await Promise.all([pageInfo(context, route), textAt(context, `/assets/markdown/${route}.md`)]);
  const found = sectionsOf(markdown, headings, section);
  if (found) return archivedNotice(page, site.origin || context.origin) + found;
  const target = movedTarget(moved, section);
  if (target) {
    const targetRoute = pageRoute(target.path, data);
    const notice = archivedNotice(target.path, site.origin || context.origin);
    if (!target.fragment) return notice + (await textAt(context, `/assets/markdown/${targetRoute}.md`));
    const [{ headings: targetHeadings }, targetMarkdown] = await Promise.all([
      pageInfo(context, targetRoute),
      textAt(context, `/assets/markdown/${targetRoute}.md`),
    ]);
    const movedFound = sectionsOf(targetMarkdown, targetHeadings, target.fragment);
    if (movedFound) return notice + movedFound;
  }
  throw new Error('No heading on that page matches section. get_page_info returns the headings of a page.');
}

const PATH = {
  type: 'string',
  minLength: 1,
  description: 'The page to read: a path that starts with "/", such as /docs/start-site, or a URL of these docs. A fragment such as #a-section is ignored.',
};

function pageOf(path: unknown, context: Context) {
  if (typeof path !== 'string' || !path) throw new Error('path must be a page path, such as /docs/start-site.');
  return pagePath(path, context);
}

const TOOLS: Tool[] = [
  {
    name: 'search_docs',
    title: 'Search Exact docs',
    description:
      'Searches the Exact docs. Use it first, to find the pages that answer a question. Returns the matching sections as JSON, each with a title, a path and a URL: pass a path to get_page_markdown to read the page. A query that matches no page returns an empty list.',
    inputSchema: {
      type: 'object',
      properties: {
        query: { type: 'string', minLength: 1, maxLength: MAX_QUERY_LENGTH, description: 'What to search for, in a few words, such as "deep link" or "tabs".' },
        limit: { type: 'integer', minimum: 1, maximum: 20, default: 10, description: 'How many sections to return, from 1 to 20. The default is 10.' },
      },
      required: ['query'],
      additionalProperties: false,
    },
    annotations: { title: 'Search Exact docs', ...READ_ONLY },
    async answer({ query, limit = 10 }, context) {
      if (typeof query !== 'string' || !query.trim()) throw new Error('query must be a non-empty string, such as "deep link".');
      if (query.length > MAX_QUERY_LENGTH) throw new Error(`query must be at most ${MAX_QUERY_LENGTH} characters.`);
      if (typeof limit !== 'number' || !Number.isInteger(limit) || limit < 1 || limit > 20) throw new Error('limit must be a whole number from 1 to 20.');
      return searchSections(normalized(query), limit, context);
    },
  },
  {
    name: 'get_page_markdown',
    title: 'Get Exact docs page as Markdown',
    description:
      'Returns one page of the Exact docs as Markdown, with its title, description and date of last change in frontmatter. Use it to read a page that search_docs, list_sections or get_site_overview found. With a section, it returns only that part of the page, below its parent headings and without the frontmatter.',
    inputSchema: {
      type: 'object',
      properties: {
        path: PATH,
        section: {
          type: 'string',
          description: 'The part to read: a section slug from get_page_info, or the fragment of a path that search_docs returned, such as routes-with-parameters. A heading\'s text also works, and returns every section with that heading. Leave it out for the whole page.',
        },
      },
      required: ['path'],
      additionalProperties: false,
    },
    annotations: { title: 'Get Exact docs page as Markdown', ...READ_ONLY },
    async answer({ path, section = '' }, context) {
      const page = pageOf(path, context);
      if (typeof section !== 'string') throw new Error('section must be a string, such as routes-with-parameters.');
      return section ? sectionMarkdown(context, page, section) : textAt(context, `${page === '/' ? '/index' : page}.md`);
    },
  },
  {
    name: 'get_page_info',
    title: 'Get Exact docs page details',
    description:
      'Returns the path, title, description, date of last change and headings of one page of the Exact docs as JSON, without its text. Each heading below the title has a section slug: pass it to get_page_markdown to read only that part of a long page.',
    inputSchema: { type: 'object', properties: { path: PATH }, required: ['path'], additionalProperties: false },
    annotations: { title: 'Get Exact docs page details', ...READ_ONLY },
    async answer({ path }, context) {
      const route = pageRoute(pageOf(path, context), await siteData(context));
      return pageDetails(await pageInfo(context, route));
    },
  },
  {
    name: 'get_site_overview',
    title: 'Get Exact docs overview',
    description:
      'Returns llms.txt: the index of every page of the Exact docs, grouped by section, each with its Markdown URL and a one-line description. Use it to see what the docs cover, or when search_docs finds nothing.',
    inputSchema: { type: 'object', properties: {}, additionalProperties: false },
    annotations: { title: 'Get Exact docs overview', ...READ_ONLY },
    answer: (_args, context) => textAt(context, '/llms.txt'),
  },
  {
    name: 'list_sections',
    title: 'List Exact docs sections',
    description:
      'Without arguments, returns each area of the docs sidebar with the names of its sections as JSON. With an area, returns the pages of that area, or of one of its sections, each with its section, title and path, and the guide it is part of. Use it to browse one topic without reading the whole index.',
    inputSchema: {
      type: 'object',
      properties: {
        area: { type: 'string', description: 'A sidebar area: home, learn or reference. Leave it out to list the areas.' },
        section: { type: 'string', description: 'The name of one of the area\'s sections, such as Games. Leave it out for the whole area.' },
      },
      additionalProperties: false,
    },
    annotations: { title: 'List Exact docs sections', ...READ_ONLY },
    async answer({ area = '', section = '' }, context) {
      if (typeof area !== 'string' || typeof section !== 'string') throw new Error('area and section must be strings.');
      const { tabs, groups } = await siteData(context);
      const inArea = (id: string) => groups.filter(({ tab }) => tab === id);
      const areas = tabs.map(({ id }) => id);
      if (!area) {
        if (section) throw new Error(`section needs an area. The areas: ${areas.join(', ')}.`);
        return JSON.stringify(areas.map(id => ({ area: id, sections: inArea(id).map(({ title }) => title) })));
      }
      if (!areas.includes(area)) throw new Error(`No area has that name. The areas: ${areas.join(', ')}.`);
      const listed = inArea(area).filter(({ title }) => !section || title === section);
      if (!listed.length) throw new Error(`No section of that area has that name. Its sections: ${inArea(area).map(({ title }) => title).join(', ')}.`);
      return JSON.stringify(listed.flatMap(({ title: name, items }) => items.map(({ title, href, parent }) => {
        const guide = items.find(({ route }) => route === parent);
        return { section: name, ...(guide && { group: guide.title }), title, path: href };
      })));
    },
  },
];

const TOOL_LIST = TOOLS.map(({ answer, ...definition }) => definition);

// No error message repeats what the caller sent.
async function callTool(params: Params, context: Context) {
  const tool = TOOLS.find(candidate => candidate.name === params.name);
  if (!tool) throw new RpcError(200, INVALID_PARAMS, `No tool has that name. The tools: ${TOOLS.map(({ name }) => name).join(', ')}.`);
  const args = params.arguments === undefined ? {} : params.arguments;
  if (!isObject(args)) throw new RpcError(200, INVALID_PARAMS, 'arguments must be an object.');
  try {
    const taken = Object.keys(tool.inputSchema.properties as object);
    if (Object.keys(args).some(key => !taken.includes(key))) throw new Error(`${tool.name} takes ${taken.length ? `only ${taken.join(' and ')}` : 'no arguments'}.`);
    return { content: [{ type: 'text', text: await tool.answer(args, context) }] };
  } catch (error) {
    return { content: [{ type: 'text', text: error instanceof Error ? error.message : String(error) }], isError: true };
  }
}

const unsupportedVersion = (requested: unknown) =>
  new RpcError(400, UNSUPPORTED_PROTOCOL_VERSION, `Unsupported protocol version. This server supports ${SUPPORTED_VERSIONS.join(', ')}.`, {
    supported: SUPPORTED_VERSIONS,
    requested: String(requested),
  });

const unknownMethod = (status: number) => new RpcError(status, METHOD_NOT_FOUND, 'This server does not answer that method.');

async function legacyResult(request: Request, method: string, params: Params, context: Context) {
  const version = request.headers.get('MCP-Protocol-Version');
  if (version !== null && !LEGACY_VERSIONS.includes(version)) throw unsupportedVersion(version);
  if (method === 'initialize') {
    const asked = params.protocolVersion;
    const protocolVersion = typeof asked === 'string' && LEGACY_VERSIONS.includes(asked) ? asked : LEGACY_VERSIONS[0];
    return { protocolVersion, capabilities: CAPABILITIES, serverInfo: serverInfo(context.origin), instructions: INSTRUCTIONS };
  }
  if (method === 'ping') return {};
  if (method === 'tools/list') return { tools: TOOL_LIST };
  if (method === 'tools/call') return callTool(params, context);
  throw unknownMethod(200);
}

function headerMismatch(request: Request, method: string, params: Params, version: unknown) {
  const mirrored: [string, unknown][] = [['MCP-Protocol-Version', version], ['Mcp-Method', method]];
  if (NAMED[method]) mirrored.push(['Mcp-Name', params[NAMED[method]]]);
  for (const [name, bodyValue] of mirrored) {
    const sent = request.headers.get(name);
    if (sent === null) return `The ${name} header is missing.`;
    // Only Mcp-Name may carry its value in Base64.
    if ((name === 'Mcp-Name' ? decodedHeader(sent) : sent) !== bodyValue) return `The ${name} header does not match the body.`;
  }
}

async function modernResult(request: Request, method: string, params: Params, version: unknown, context: Context) {
  const mismatch = headerMismatch(request, method, params, version);
  if (mismatch) throw new RpcError(400, HEADER_MISMATCH, mismatch);
  if (version !== MODERN_VERSION) throw unsupportedVersion(version);
  if (!isObject((params._meta as Params)[CLIENT_CAPABILITIES_KEY])) throw new RpcError(400, INVALID_PARAMS, `_meta has no ${CLIENT_CAPABILITIES_KEY} object.`);
  const complete = { resultType: 'complete', _meta: { [SERVER_INFO_KEY]: serverInfo(context.origin) } };
  const cacheable = { ttlMs: LIST_TTL_MS, cacheScope: 'public' };
  if (method === 'server/discover') return { ...complete, ...cacheable, supportedVersions: SUPPORTED_VERSIONS, capabilities: CAPABILITIES, instructions: INSTRUCTIONS };
  if (method === 'tools/list') return { ...complete, ...cacheable, tools: TOOL_LIST };
  if (method === 'tools/call') return { ...complete, ...(await callTool(params, context)) };
  throw unknownMethod(404);
}

// The id is left out for a notification, and null where the request's id could not be read (JSON-RPC 2.0 §5).
const failure = (id: string | number | null | undefined, { status, code, message, data }: RpcError): Answer =>
  ({ status, body: { jsonrpc: '2.0', ...(id !== undefined && { id }), error: { code, message, ...(data && { data }) } } });

async function answer(request: Request, message: unknown, context: Context): Promise<Answer> {
  if (!isMessage(message)) {
    return failure(null, new RpcError(400, INVALID_REQUEST, 'The body is not a JSON-RPC 2.0 request. Send one object with "jsonrpc": "2.0", an "id", a "method" and its "params".'));
  }
  if (message.id === undefined) {
    const version = request.headers.get('MCP-Protocol-Version');
    return version === null || SUPPORTED_VERSIONS.includes(version) ? { status: 202 } : failure(undefined, unsupportedVersion(version));
  }
  const params = message.params ?? {};
  const version = isObject(params._meta) ? params._meta[PROTOCOL_VERSION_KEY] : undefined;
  const modern = version !== undefined || request.headers.get('MCP-Protocol-Version') === MODERN_VERSION;
  try {
    const result = modern ? await modernResult(request, message.method, params, version, context) : await legacyResult(request, message.method, params, context);
    return { status: 200, body: { jsonrpc: '2.0', id: message.id, result } };
  } catch (error) {
    return failure(message.id, error instanceof RpcError ? error : new RpcError(500, INTERNAL_ERROR, 'The server could not answer. Try again.'));
  }
}

function reply(status: number, body?: object, headers: Record<string, string> = {}) {
  const type = body ? { 'Content-Type': JSON_TYPE } : {};
  return new Response(body ? JSON.stringify(body) : null, { status, headers: { ...type, 'Cache-Control': 'no-store', ...ENDPOINT_HEADERS, ...headers } });
}

const replied = ({ status, body }: Answer) => reply(status, body);
const refused = (status: number, code: number, message: string, id?: null) => replied(failure(id, new RpcError(status, code, message)));
// Any origin may call the server, so only an Origin that is not an origin is invalid (MCP Streamable HTTP,
// "Security & Endpoint"). The check guards a local server against DNS rebinding; this one is public, needs no
// sign-in, only reads, and is reached only through the site's own host names, so a rebound name never routes to it.
const isOrigin = (value: string) => value === 'null' || (URL.canParse(value) && new URL(value).origin === value);

// A 2025-03-26 batch: requests and notifications of that version, never initialize. Its answers come as server-sent
// events, since that version's JSON response holds one object.
async function answerBatch(request: Request, batch: unknown[], context: Context): Promise<Response> {
  const version = request.headers.get('MCP-Protocol-Version');
  const legacy = (message: unknown) => isMessage(message) && message.method !== 'initialize' && !(isObject(message.params?._meta) && PROTOCOL_VERSION_KEY in message.params._meta);
  if (!batch.length || batch.length > MAX_BATCH || (version !== null && version !== '2025-03-26') || !batch.every(legacy)) {
    return refused(400, INVALID_REQUEST, `A batch is 1 to ${MAX_BATCH} requests or notifications of protocol version 2025-03-26, without initialize.`, null);
  }
  const events: string[] = [];
  for (const message of batch) {
    const { body } = await answer(request, message, context);
    if (body) events.push(`event: message\ndata: ${JSON.stringify(body)}\n\n`);
  }
  if (!events.length) return reply(202);
  return new Response(events.join(''), { headers: { 'Content-Type': 'text/event-stream; charset=utf-8', 'Cache-Control': 'no-store', ...ENDPOINT_HEADERS } });
}

export async function serveMcp(request: Request, url: URL, assets: Assets, paths: ReadonlySet<string>, wait?: Wait): Promise<Response> {
  if (request.method === 'OPTIONS') return reply(204);
  if (request.method !== 'POST') return reply(405, undefined, { Allow: 'POST, OPTIONS' });
  const origin = request.headers.get('Origin');
  if (origin !== null && !isOrigin(origin)) return refused(403, INVALID_REQUEST, 'The Origin header is not an origin.');
  // An HTML form can send only other types, so a page elsewhere cannot have a browser show this endpoint's answer.
  const type = request.headers.get('Content-Type');
  if (type !== null && !/^application\/json\s*(;|$)/i.test(type)) return refused(415, INVALID_REQUEST, 'Send the request as application/json.');
  const raw = await bodyWithin(request, MAX_BODY_BYTES);
  if (raw === null) return refused(413, INVALID_REQUEST, `The body is longer than ${MAX_BODY_BYTES} bytes.`, null);
  const body = parsedJson(raw);
  if (body === undefined) return refused(400, PARSE_ERROR, 'The body is not JSON. Send one JSON-RPC 2.0 request.', null);
  const context = { origin: url.origin, assets, paths, wait };
  return Array.isArray(body) ? answerBatch(request, body, context) : replied(await answer(request, body, context));
}

export async function serveServerCard(request: Request, url: URL): Promise<Response> {
  if (request.method === 'OPTIONS') return new Response(null, { status: 204, headers: CARD_HEADERS });
  if (request.method !== 'GET' && request.method !== 'HEAD') return new Response(null, { status: 405, headers: { ...CARD_HEADERS, Allow: 'GET, HEAD, OPTIONS' } });
  const body = `${JSON.stringify(serverCard(url.origin), null, 2)}\n`;
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(body)));
  const tag = `"${Array.from(digest.slice(0, 8), byte => byte.toString(16).padStart(2, '0')).join('')}"`;
  const headers = { ...CARD_HEADERS, 'Content-Type': 'application/mcp-server-card+json', 'Cache-Control': 'public, max-age=3600', ETag: tag };
  // A compressing proxy may weaken the tag, and If-None-Match compares weakly (RFC 9110 §13.1.2).
  const match = request.headers.get('If-None-Match')?.trim();
  const tags = match === '*' ? [tag] : (match?.match(/(?:W\/)?"[^"]*"/g) ?? []).map(value => value.replace(/^W\//, ''));
  if (tags.includes(tag)) return new Response(null, { status: 304, headers });
  return new Response(request.method === 'HEAD' ? null : body, { headers });
}
