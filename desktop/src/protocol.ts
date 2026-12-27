/**
 * `kanz://app/`: the page's files, `/v1/*` passed to the server with the token added here, and
 * `/shell/*`, which the window answers itself. The page's origin stays the same when a restarted server has another port.
 */
import { readFile } from "node:fs/promises";
import { Agent, type IncomingMessage, request as send } from "node:http";
import { extname, join, resolve, sep } from "node:path";
import { pipeline, Readable, Transform } from "node:stream";
import type { ServerInfo } from "./server.ts";
import { isUpdates, updates } from "./updates/routes.ts";
import type { UpdatesPort } from "./updates/types.ts";

export const APP_URL = "kanz://app/";

export function isApp(url: string): boolean {
  try {
    const { protocol, host } = new URL(url);
    return protocol === "kanz:" && host === "app";
  } catch {
    return false;
  }
}

/** The page's own files and nothing else. WebAssembly needs its own word to be compiled. */
export const CSP = [
  "default-src 'none'",
  "script-src 'self' 'wasm-unsafe-eval'",
  "style-src 'self'",
  "img-src 'self'",
  "font-src 'self'",
  "connect-src 'self'",
  "worker-src 'self'",
  "base-uri 'none'",
  "form-action 'none'",
  "frame-ancestors 'none'",
].join("; ");

const TYPES: Record<string, string> = {
  ".css": "text/css; charset=utf-8",
  ".html": "text/html; charset=utf-8",
  ".ico": "image/x-icon",
  ".js": "text/javascript; charset=utf-8",
  ".json": "application/json",
  ".mjs": "text/javascript; charset=utf-8",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".txt": "text/plain; charset=utf-8",
  ".wasm": "application/wasm",
  ".webp": "image/webp",
  ".woff2": "font/woff2",
};

const SECURITY = { "content-security-policy": CSP, "x-content-type-options": "nosniff" };

function plain(status: number, text: string): Response {
  return new Response(text, {
    status,
    headers: { ...SECURITY, "content-type": "text/plain; charset=utf-8" },
  });
}

/** The file of an address inside `root`, or null when it points out of it. */
function fileOf(root: string, pathname: string): string | null {
  let path: string;
  try {
    path = decodeURIComponent(pathname);
  } catch {
    return null;
  }
  if (path.includes("\0")) return null;
  const file = resolve(join(root, path));
  return file.startsWith(resolve(root) + sep) ? file : null;
}

async function page(root: string, request: Request, pathname: string): Promise<Response> {
  if (request.method !== "GET" && request.method !== "HEAD") return plain(405, "Not allowed.");
  // An address whose last part has no extension is one of the page's routes.
  const route = !pathname.slice(pathname.lastIndexOf("/")).includes(".");
  const file = fileOf(root, pathname);
  if (!file && pathname !== "/") return plain(404, "There is no such file.");
  const path = route || !file ? join(root, "index.html") : file;
  try {
    return new Response(await readFile(path), {
      headers: {
        ...SECURITY,
        "content-type": TYPES[extname(path)] ?? "application/octet-stream",
        "cache-control": "no-cache",
      },
    });
  } catch {
    return route
      ? plain(500, "The page is missing from this installation of Kanz.")
      : plain(404, "There is no such file.");
  }
}

/** A refusal in the server's own shape. */
function unreachable(): Response {
  return Response.json(
    {
      code: "server_unreachable",
      message: "The server cannot be reached.",
      next: "Wait a moment and try again.",
      candidates: [],
      changes: [],
    },
    { status: 503 },
  );
}

/**
 * Overwrites the token wherever it appears in a stream, keeping the length. A chunk passes at once,
 * but for an end that could be the start of the token.
 */
export function redact(token: string): Transform {
  const secret = Buffer.from(token);
  const mask = Buffer.alloc(secret.length, "*");
  let held: Buffer = Buffer.alloc(0);
  return new Transform({
    transform(chunk: Buffer, _encoding, done) {
      const bytes = Buffer.concat([held, chunk]);
      let end = 0;
      for (let at = bytes.indexOf(secret); at >= 0; at = bytes.indexOf(secret, end)) {
        mask.copy(bytes, at);
        end = at + secret.length;
      }
      let keep = Math.min(secret.length - 1, bytes.length - end);
      while (keep > 0 && !secret.subarray(0, keep).equals(bytes.subarray(bytes.length - keep))) {
        keep -= 1;
      }
      const passed = bytes.length - keep;
      held = bytes.subarray(passed);
      done(null, passed > 0 ? bytes.subarray(0, passed) : undefined);
    },
    flush(done) {
      done(null, held);
    },
  });
}

/** Headers about the page's origin or its connection. */
const NOT_SENT = [
  "authorization",
  "connection",
  "content-length",
  "cookie",
  "host",
  "origin",
  "referer",
];
const NOT_RETURNED = ["connection", "keep-alive", "set-cookie", "transfer-encoding"];

const agent = new Agent({ keepAlive: true });

/** `node:http` and not `fetch`, which gives up on an event stream that is quiet for five minutes. */
function forward(request: Request, body: Buffer | null, server: ServerInfo) {
  const { pathname, search } = new URL(request.url);
  const headers = new Headers(request.headers);
  for (const name of NOT_SENT) headers.delete(name);
  headers.set("authorization", `Bearer ${server.token}`);
  // A compressed answer could carry the token past `redact`.
  headers.set("accept-encoding", "identity");
  if (body?.length) headers.set("content-length", String(body.length));
  return new Promise<IncomingMessage>((resolve, reject) => {
    // Joined as text: a path that starts with `//` stays a path on this server.
    send(
      server.url + pathname + search,
      {
        method: request.method,
        headers: Object.fromEntries(headers),
        agent,
        signal: request.signal,
      },
      resolve,
    )
      .on("error", reject)
      .end(body);
  });
}

function answer(from: IncomingMessage, token: string): Response {
  const headers = new Headers();
  for (const [name, value] of Object.entries(from.headers)) {
    if (value === undefined || NOT_RETURNED.includes(name)) continue;
    headers.set(name, String(value).replaceAll(token, "*".repeat(token.length)));
  }
  const status = from.statusCode ?? 502;
  if (status === 204 || status === 304) {
    from.resume();
    return new Response(null, { status, headers });
  }
  // Either end closes the other: a page that goes away closes its event stream on the server.
  const body = pipeline(from, redact(token), () => {});
  return new Response(Readable.toWeb(body) as unknown as ReadableStream, { status, headers });
}

/**
 * What the page asks of the window itself. It has no preload, so it asks at an address, and the server
 * never hears of it.
 */
async function shell(request: Request, pathname: string, deps: Dependencies): Promise<Response> {
  if (isUpdates(pathname)) {
    const answer = await updates(request, pathname, await deps.updates(), deps.version);
    if (!answer) return plain(404, "There is no such address.");
    for (const [name, value] of Object.entries(SECURITY)) answer.headers.set(name, value);
    return answer;
  }
  if (pathname !== "/shell/choose-file") return plain(404, "There is no such address.");
  if (request.method !== "POST") return plain(405, "Not allowed.");
  return Response.json({ file: await deps.chooseFile() }, { headers: SECURITY });
}

export interface Dependencies {
  /** The directory of the built page. */
  readonly root: string;
  server(): Promise<ServerInfo | null>;
  /** Called when the server did not take a request. */
  unreachable(): void;
  /** Has a person choose a file. Gives its path, or null when they chose none. It is not read. */
  chooseFile(): Promise<string | null>;
  /** The version of the app. */
  readonly version: string;
  /** The updater, once there is one: it starts after the window shows. */
  updates(): Promise<UpdatesPort>;
}

export async function handle(request: Request, deps: Dependencies): Promise<Response> {
  if (!isApp(request.url)) return plain(404, "There is no such address.");
  const { pathname } = new URL(request.url);
  if (pathname.startsWith("/shell/")) return shell(request, pathname, deps);
  if (pathname !== "/v1" && !pathname.startsWith("/v1/")) return page(deps.root, request, pathname);
  const body = request.body ? Buffer.from(await request.arrayBuffer()) : null;
  const server = await deps.server();
  if (!server) return unreachable();
  try {
    return answer(await forward(request, body, server), server.token);
  } catch (error) {
    if (request.signal.aborted) throw error;
    deps.unreachable();
    return unreachable();
  }
}
