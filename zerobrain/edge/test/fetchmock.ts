// A fetch stand-in for the Graph, Threads and LinkedIn calls: routes by "METHOD url" and records every call
// (url, method, headers, body), so tests can assert exactly what would have gone out. No network is used.
import { vi } from "vitest";

export interface Call {
  url: string;
  method: string;
  headers: Record<string, string>;
  body: string;
}
type Handler = (c: Call) => Response | Promise<Response>;

export const res = (body: unknown, status = 200, headers: Record<string, string> = {}) =>
  new Response(typeof body === "string" ? body : JSON.stringify(body), { status, headers: { "content-type": "application/json", ...headers } });
export const graphErr = (status: number, code: number, message: string) => res({ error: { message, type: "OAuthException", code } }, status);

export function mockFetch(routes: Array<[string | RegExp, Handler]>) {
  const calls: Call[] = [];
  vi.stubGlobal("fetch", async (input: any, init: any = {}) => {
    const url = String(input);
    const method = String(init.method ?? "GET").toUpperCase();
    const headers: Record<string, string> = {};
    for (const [k, v] of Object.entries(init.headers ?? {})) headers[k.toLowerCase()] = String(v);
    const body = init.body === undefined ? "" : typeof init.body === "string" ? init.body : `(bytes ${init.body.byteLength ?? init.body.length})`;
    const c = { url, method, headers, body };
    calls.push(c);
    const key = `${method} ${url}`;
    for (const [m, h] of routes) if (typeof m === "string" ? key.startsWith(m) : m.test(key)) return h(c);
    throw new TypeError(`unexpected fetch: ${key}`);
  });
  return calls;
}
/** The JSON or form body of a call, as an object. */
export function bodyOf(c: Call): any {
  if (c.headers["content-type"] === "application/x-www-form-urlencoded") return Object.fromEntries(new URLSearchParams(c.body));
  return c.body ? JSON.parse(c.body) : null;
}
