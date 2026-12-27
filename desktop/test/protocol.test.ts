import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { Readable } from "node:stream";
import fc from "fast-check";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { CSP, handle, isApp, redact } from "../src/protocol.ts";
import { ensureServer, type Server } from "../src/server.ts";
import { isReleasePage } from "../src/updates/routes.ts";
import type { UpdateState } from "../src/updates/types.ts";

let root: string;
let server: Server;
const unreachable = vi.fn();
const chooseFile = vi.fn(async (): Promise<string | null> => null);

const listeners = new Set<(state: UpdateState) => void>();
const available: UpdateState = {
  kind: "available",
  version: "0.5.0",
  notes: "- new",
  publishedAt: null,
  size: 100,
  page: "https://github.com/timscave/kanz/releases/tag/v0.5.0",
};
const updater = {
  state: vi.fn((): UpdateState => available),
  onState: (listener: (state: UpdateState) => void) => {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
  check: vi.fn(async () => ({ ok: true as const, state: available })),
  download: vi.fn(),
  retry: vi.fn(),
  restart: vi.fn(async () => ({
    ok: false as const,
    reason: "cancelled" as const,
    message: "Update cancelled",
  })),
  settings: () => ({ enabled: true, forcedOff: false }),
  setEnabled: vi.fn((enabled: boolean) => ({ enabled, forcedOff: false })),
};

beforeAll(async () => {
  root = mkdtempSync(join(tmpdir(), "kanz-protocol-"));
  mkdirSync(join(root, "ui/assets"), { recursive: true });
  mkdirSync(join(root, "ui-private"));
  writeFileSync(join(root, "ui/index.html"), "<p>the page</p>");
  writeFileSync(join(root, "ui/assets/core.wasm"), "wasm");
  writeFileSync(join(root, "ui/assets/a b.js"), "script");
  writeFileSync(join(root, "secret.txt"), "secret");
  writeFileSync(join(root, "ui-private/secret.txt"), "secret");
  const own = readFileSync(resolve(import.meta.dirname, "../package.json"), "utf8");
  server = await ensureServer({
    binary: resolve(import.meta.dirname, "../fake/kanz.mjs"),
    version: JSON.parse(own).version,
    data: join(root, "data"),
    log: join(root, "serve.log"),
    record: join(root, "record"),
  });
});

afterAll(async () => {
  await server?.stop();
  rmSync(root, { recursive: true, force: true });
});

const ask = (address: string, init?: RequestInit, info = async () => server.info) =>
  handle(new Request(address.startsWith("kanz:") ? address : `kanz://app${address}`, init), {
    root: join(root, "ui"),
    server: info,
    unreachable,
    chooseFile,
    version: "0.4.0",
    updates: async () => updater,
  });

describe("the page's files", () => {
  it("come with their type and the policy", async () => {
    const page = await ask("/");
    expect(await page.text()).toBe("<p>the page</p>");
    expect(page.headers.get("content-type")).toContain("text/html");
    expect(page.headers.get("content-security-policy")).toBe(CSP);
    const wasm = await ask("/assets/core.wasm");
    expect(wasm.headers.get("content-type")).toBe("application/wasm");
    expect(await (await ask("/assets/a%20b.js")).text()).toBe("script");
  });

  it("give the page for its routes and 404 for a missing file", async () => {
    for (const route of ["/budget", "/accounts/12", "/budget?month=2026-12", "/assets/"]) {
      expect(await (await ask(route)).text()).toBe("<p>the page</p>");
    }
    expect((await ask("/assets/gone.js")).status).toBe(404);
  });

  it("are the only files there are", async () => {
    for (const path of [
      "/../secret.txt",
      "/%2e%2e/secret.txt",
      "/..%2fsecret.txt",
      "/assets/..%2f..%2fsecret.txt",
      "/..%2fui-private%2fsecret.txt",
      `/..%2f..%2f..%2f..%2f..%2f..${encodeURIComponent(join(root, "secret.txt"))}`,
      "/%00.txt",
      "/%ff.txt",
    ]) {
      const response = await ask(path);
      expect(response.status, path).toBe(404);
      expect(await response.text()).not.toBe("secret");
    }
  });

  it("are read and never written", async () => {
    expect((await ask("/index.html", { method: "POST", body: "x" })).status).toBe(405);
  });
});

describe("the file dialog", () => {
  it("gives the page the path of what was chosen, and nothing when it was closed", async () => {
    const choose = () => ask("/shell/choose-file", { method: "POST" });
    expect(await (await choose()).json()).toEqual({ file: null });
    chooseFile.mockResolvedValueOnce("/media/usb/laptop.kanz");
    expect(await (await choose()).json()).toEqual({ file: "/media/usb/laptop.kanz" });
  });

  it("opens for nothing else", async () => {
    chooseFile.mockClear();
    expect((await ask("/shell/choose-file")).status).toBe(405);
    expect((await ask("/shell/other", { method: "POST" })).status).toBe(404);
    expect(chooseFile).not.toHaveBeenCalled();
  });
});

describe("the policy", () => {
  it("allows the app's own origin, WebAssembly and nothing else", () => {
    const sources = CSP.split("; ").flatMap((rule) => rule.split(" ").slice(1));
    expect(new Set(sources)).toEqual(new Set(["'self'", "'none'", "'wasm-unsafe-eval'"]));
  });
});

describe("a request to the server", () => {
  it("gets the token in the main process, whatever the page put there", async () => {
    // The stand-in answers 401 to any other.
    const response = await ask("/v1/echo?month=2026-12", {
      method: "POST",
      headers: { authorization: "Bearer guess", "content-type": "application/json" },
      body: '{"amount": "120+35.50"}',
    });
    expect(response.status).toBe(200);
    const seen = await response.json();
    expect(seen).toMatchObject({
      method: "POST",
      url: "/v1/echo?month=2026-12",
      body: '{"amount": "120+35.50"}',
    });
    expect(seen.headers["content-type"]).toBe("application/json");
    expect(seen.headers).not.toHaveProperty("origin");
  });

  it("never gives the token back, in a header or a body", async () => {
    const { token } = server.info;
    const response = await ask("/v1/echo");
    const headers = JSON.stringify([...response.headers]);
    const body = await response.text();
    expect(headers + body).not.toContain(token);
    // It was there: both show where it stood.
    expect(response.headers.get("x-token")).toBe(`it is ${"*".repeat(token.length)}`);
    expect(JSON.parse(body).headers.authorization).toBe(`Bearer ${"*".repeat(token.length)}`);
  });

  it("carries a method, an empty answer and a refusal through", async () => {
    const deleted = await ask("/v1/echo", { method: "DELETE", body: "{}" });
    expect(await deleted.json()).toMatchObject({ method: "DELETE", body: "{}" });
    expect((await ask("/v1/nothing")).status).toBe(204);
    expect((await ask("/v1/unknown")).status).toBe(404);
  });

  it("goes nowhere but /v1 of the server", async () => {
    // Not in the contract for the page, so it is a route like any other.
    expect(await (await ask("/health")).text()).toBe("<p>the page</p>");
    expect(await (await ask("/v1/../health")).text()).toBe("<p>the page</p>");
    expect((await ask("kanz://elsewhere/v1/snapshot")).status).toBe(404);
  });

  it("waits for a server that is starting", async () => {
    let ready = (_info: Server["info"]) => {};
    const starting = new Promise<Server["info"]>((done) => {
      ready = done;
    });
    const response = ask("/v1/snapshot", {}, () => starting);
    ready(server.info);
    expect((await response).status).toBe(200);
  });

  it("is refused in the server's own shape when there is none", async () => {
    const none = await ask("/v1/snapshot", {}, async () => null as never);
    expect(none.status).toBe(503);
    unreachable.mockClear();
    const gone = { ...server.info, url: "http://127.0.0.1:1" };
    const lost = await ask("/v1/snapshot", {}, async () => gone);
    expect(lost.status).toBe(503);
    expect(await lost.json()).toMatchObject({ code: "server_unreachable", candidates: [] });
    expect(unreachable).toHaveBeenCalledOnce();
  });
});

describe("the event stream", () => {
  const open = async () => (await (await ask("/v1/streams")).json()).streams;

  it("arrives event by event, and closes on the server when the page closes it", async () => {
    const response = await ask("/v1/events", { headers: { "last-event-id": "7" } });
    expect(response.headers.get("content-type")).toBe("text/event-stream");
    const reader = (response.body as ReadableStream<Uint8Array>).getReader();
    const seen: string[] = [];
    while (seen.length < 3) {
      const { value } = await reader.read();
      seen.push(Buffer.from(value ?? []).toString());
    }
    expect(seen).toEqual(
      [8, 9, 10].map((id) => `event: change\nid: ${id}\ndata: {"version": ${id}}\n\n`),
    );
    expect(await open()).toBe(1);
    await reader.cancel();
    await expect.poll(open).toBe(0);
  });

  it("closes when its request is given up", async () => {
    const giveUp = new AbortController();
    await ask("/v1/events", { signal: giveUp.signal });
    expect(await open()).toBe(1);
    giveUp.abort();
    await expect.poll(open).toBe(0);
  });
});

describe("hiding the token in a stream", () => {
  const through = async (token: string, chunks: Buffer[]) =>
    Buffer.concat(await Readable.from(chunks).pipe(redact(token)).toArray());

  it("finds it across any split, and changes nothing else", async () => {
    const token = "abcabd";
    const text = fc.array(fc.constantFrom("a", "b", "c", "abc", token, "é"), { maxLength: 30 });
    await fc.assert(
      fc.asyncProperty(text, fc.array(fc.nat(60), { maxLength: 10 }), async (parts, cuts) => {
        const bytes = Buffer.from(parts.join(""));
        const at = [0, ...cuts.sort((a, b) => a - b), bytes.length];
        const chunks = at.slice(1).map((end, index) => bytes.subarray(at[index], end));
        const passed = (await through(token, chunks)).toString();
        expect(passed).toBe(bytes.toString().replaceAll(token, "******"));
      }),
    );
  });

  it("holds nothing back that cannot be the token", async () => {
    const stream = redact("secret");
    stream.write("data: 1\n\n");
    expect(String(stream.read())).toBe("data: 1\n\n");
  });
});

describe("the app's own addresses", () => {
  it("are those of kanz://app", () => {
    expect(isApp("kanz://app/budget")).toBe(true);
    for (const url of ["kanz://retry/", "https://app/", "file:///app", "kanz:app", "nonsense"]) {
      expect(isApp(url)).toBe(false);
    }
  });
});

describe("the updates", () => {
  const post = (path: string, body?: string) =>
    ask(`/shell/updates/${path}`, { method: "POST", ...(body ? { body } : {}) });

  it("are given with the version and the setting", async () => {
    const answer = await ask("/shell/updates");
    expect(answer.headers.get("content-security-policy")).toBe(CSP);
    expect(await answer.json()).toEqual({
      version: "0.4.0",
      state: available,
      settings: { enabled: true, forcedOff: false },
    });
  });

  it("are checked, downloaded, tried again and installed when the page asks", async () => {
    expect(await (await post("check")).json()).toEqual({ ok: true, state: available });
    await post("download");
    expect(updater.download).toHaveBeenCalledOnce();
    await post("retry");
    expect(updater.retry).toHaveBeenCalledOnce();
    expect(await (await post("restart")).json()).toMatchObject({ reason: "cancelled" });
  });

  it("are turned on and off, and take nothing else", async () => {
    const off = await post("settings", '{"enabled":false}');
    expect(await off.json()).toEqual({ enabled: false, forcedOff: false });
    for (const body of ["{", "{}", '{"enabled":1}', "null"]) {
      expect((await post("settings", body)).status, body).toBe(400);
    }
    expect(updater.setEnabled).toHaveBeenCalledExactlyOnceWith(false);
  });

  it("come as they change, until the page goes away", async () => {
    const answer = await ask("/shell/updates/events");
    expect(answer.headers.get("content-type")).toBe("text/event-stream");
    const reader = (answer.body as ReadableStream<Uint8Array>).getReader();
    const next = async () => {
      const text = new TextDecoder().decode((await reader.read()).value);
      expect(text).toMatch(/^data: .*\n\n$/);
      return JSON.parse(text.slice(6));
    };
    expect(await next()).toEqual(available);
    for (const listener of listeners) listener({ kind: "checking" });
    expect(await next()).toEqual({ kind: "checking" });
    expect(listeners.size).toBe(1);
    await reader.cancel();
    expect(listeners.size).toBe(0);
  });

  it("have no other address, and none takes the wrong method", async () => {
    for (const [method, path] of [
      ["GET", "/shell/updates/check"],
      ["POST", "/shell/updates"],
      ["POST", "/shell/updates/install"],
      ["GET", "/shell/updatesx"],
    ] as const) {
      expect((await ask(path, { method })).status, path).toBe(404);
    }
  });

  it("open the page of a release in the browser, and no other link", () => {
    const releases = "https://github.com/timscave/kanz/releases/tag";
    expect(isReleasePage(`${releases}/v0.4.0`)).toBe(true);
    for (const url of [
      `${releases}/v0.4.0/../../../../evil`,
      `${releases}/latest`,
      "https://github.com/timscave/kanz/issues/1",
      "https://github.com.example.com/timscave/kanz/releases/tag/v0.4.0",
      "http://github.com/timscave/kanz/releases/tag/v0.4.0",
      "file:///etc/passwd",
    ]) {
      expect(isReleasePage(url), url).toBe(false);
    }
  });
});
