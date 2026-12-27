/**
 * The updates as the page asks for them: `/shell/updates` and what is under it. The page has no
 * preload, so these are addresses, like the rest of `/shell/` (`protocol.ts`).
 */
import type { UpdatesPort } from "./types.ts";

const UPDATES = "/shell/updates";

export const isUpdates = (pathname: string): boolean =>
  pathname === UPDATES || pathname.startsWith(`${UPDATES}/`);

/** The states as they come, the one there is now first. */
function states(port: UpdatesPort, signal: AbortSignal): Response {
  let stop = () => {};
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      const encoder = new TextEncoder();
      const send = (state: unknown) =>
        controller.enqueue(encoder.encode(`data: ${JSON.stringify(state)}\n\n`));
      const off = port.onState(send);
      stop = () => {
        off();
        stop = () => {};
      };
      signal.addEventListener("abort", () => stop());
      send(port.state());
    },
    cancel: () => stop(),
  });
  return new Response(body, {
    headers: { "content-type": "text/event-stream", "cache-control": "no-store" },
  });
}

/** The answer to a request of the page, or null when there is no such address. */
export async function updates(
  request: Request,
  pathname: string,
  port: UpdatesPort,
  version: string,
): Promise<Response | null> {
  const asked = `${request.method} ${pathname.slice(UPDATES.length)}`;
  switch (asked) {
    case "GET ":
      return Response.json({ version, state: port.state(), settings: port.settings() });
    case "GET /events":
      return states(port, request.signal);
    case "POST /check":
      return Response.json(await port.check());
    case "POST /download":
      port.download();
      return Response.json(port.state());
    case "POST /retry":
      port.retry();
      return Response.json(port.state());
    case "POST /restart":
      return Response.json(await port.restart());
    case "POST /settings": {
      const body: unknown = await request.json().catch(() => null);
      const enabled = (body as { enabled?: unknown } | null)?.enabled;
      if (typeof enabled !== "boolean") return new Response("Say `enabled`.", { status: 400 });
      return Response.json(port.setEnabled(enabled));
    }
    default:
      return null;
  }
}

/** Whether a link of the page may open in the browser: the page of a release, and nothing else. */
export function isReleasePage(url: string): boolean {
  return /^https:\/\/github\.com\/timscave\/kanz\/releases\/tag\/v\d+\.\d+\.\d+$/.test(url);
}
