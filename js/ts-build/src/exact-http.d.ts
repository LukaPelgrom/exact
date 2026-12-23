// The HTTP capability an action's operation may use under the app's `net.fetch` grants.
declare module "exact:http" {
  export interface RequestOptions {
    method?: string;
    /** A header the transport sets itself, such as `host` or `content-length`, is refused. */
    headers?: Record<string, string>;
    body?: string | ArrayBuffer | ArrayBufferView;
  }
  export interface Response {
    readonly status: number;
    /** Lowercase names map to the values reported by the transport, joined with `, `. */
    readonly headers: Readonly<Record<string, string | undefined>>;
    /** The whole body, held in the call's heap. */
    readonly body: ArrayBuffer;
  }
  /** Sends one request and returns the response text. Refused outside a declared operation or a granted origin. */
  export function fetch(url: string, method?: string, body?: string): string;
  /** Sends one request with headers and a binary body, and returns the status, headers and body bytes. */
  export function fetch(url: string, options: RequestOptions): Response;
}
