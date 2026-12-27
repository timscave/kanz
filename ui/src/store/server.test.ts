import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { openStore } from "./open";
import { type Follower, httpServer, NoBudget } from "./server";

/** The browser's event stream, as far as the page uses it. */
class Stream extends EventTarget {
  static readonly CLOSED = 2;
  static opened: Stream[] = [];
  readyState = 1;
  onopen?: () => void;
  onerror?: () => void;

  constructor(readonly address: string) {
    super();
    Stream.opened.push(this);
  }
  close() {
    this.readyState = Stream.CLOSED;
  }
  send(name: string, data: string, lastEventId = "") {
    this.dispatchEvent(new MessageEvent(name, { data, lastEventId }));
  }
  /** The connection ended with an answer that is no stream, after which a browser gives up. */
  fail() {
    this.close();
    this.onerror?.();
  }
}

const latest = () => Stream.opened.at(-1) as Stream;
const follower = () =>
  ({
    connected: vi.fn(),
    change: vi.fn(),
    sync: vi.fn(),
    day: vi.fn(),
    restart: vi.fn(),
  }) satisfies Follower;

beforeEach(() => {
  Stream.opened = [];
  vi.useFakeTimers();
  vi.stubGlobal("EventSource", Stream);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a lost stream is opened again after the last change that came, later each time", () => {
  const heard = follower();
  const stop = httpServer.follow(7, "", heard);
  expect(latest().address).toBe("/v1/events?after=7");
  latest().onopen?.();
  expect(heard.connected).toHaveBeenLastCalledWith(true);
  latest().send("change", '{"version":8}', "8");
  expect(heard.change).toHaveBeenCalledWith('{"version":8}');

  latest().fail();
  expect(heard.connected).toHaveBeenLastCalledWith(false);
  vi.advanceTimersByTime(250);
  expect(Stream.opened).toHaveLength(2);
  expect(latest().address).toBe("/v1/events?after=8");
  latest().fail();
  vi.advanceTimersByTime(250);
  expect(Stream.opened).toHaveLength(2);
  vi.advanceTimersByTime(250);
  expect(Stream.opened).toHaveLength(3);

  latest().fail();
  stop();
  vi.advanceTimersByTime(60_000);
  expect(Stream.opened).toHaveLength(3);
});

test("a new day and the state of a copy are told, and a restart ends the stream", () => {
  const heard = follower();
  httpServer.follow(7, "", heard);
  latest().send("day", '{"today":"2026-12-16"}');
  expect(heard.day).toHaveBeenCalledWith("2026-12-16");
  latest().send("sync", '{"role":"copy","state":"offline","text":"Offline"}');
  expect(heard.sync).toHaveBeenCalledWith({ role: "copy", state: "offline", text: "Offline" });
  latest().send("restart", "{}");
  expect(heard.restart).toHaveBeenCalledOnce();
  expect(latest().readyState).toBe(Stream.CLOSED);
});

test("a stream says which file its snapshot was of, also when it is opened again", async () => {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => new Response("{}", { headers: { "kanz-opened": "a-1" } })),
  );
  const { opened } = await httpServer.snapshot();
  httpServer.follow(7, opened, follower());
  expect(latest().address).toBe("/v1/events?after=7&opened=a-1");
  latest().send("change", '{"version":8}', "8");
  latest().fail();
  vi.advanceTimersByTime(250);
  expect(latest().address).toBe("/v1/events?after=8&opened=a-1");
});

test("a write says which file it is for, and an answer which one it is of (R49)", async () => {
  const headers = { "kanz-opened": "a-2" };
  const fetched = vi.fn<typeof fetch>(async () => Response.json({ version: 8 }, { headers }));
  vi.stubGlobal("fetch", fetched);
  const sentWith = () => new Headers(fetched.mock.lastCall?.[1]?.headers).get("kanz-opened");
  expect(await httpServer.call("undo", {}, "a-1")).toEqual({
    result: { version: 8 },
    opened: "a-2",
  });
  expect(sentWith()).toBe("a-1");
  await httpServer.call("undo", {}, "");
  expect(sentWith()).toBeNull();
});

const GONE = { code: "no_budget", message: "kanz.db was removed.", next: "Start Kanz again." };

test("a server without a budget says why, and any other failure is one to wait for", async () => {
  const answers = vi.fn<typeof fetch>();
  vi.stubGlobal("fetch", answers);
  const failure = () => httpServer.snapshot().catch((error: unknown) => error);
  answers.mockResolvedValueOnce(Response.json(GONE, { status: 503 }));
  const gone = await failure();
  expect(gone).toBeInstanceOf(NoBudget);
  expect(gone).toMatchObject({ problem: GONE });
  const busy = { code: "busy", message: "Too much is asked at once." };
  for (const other of [Response.json(busy, { status: 503 }), new Response("", { status: 502 })]) {
    answers.mockResolvedValueOnce(other);
    const failed = await failure();
    expect(failed).toBeInstanceOf(Error);
    expect(failed).not.toBeInstanceOf(NoBudget);
  }
});

test("the page is told why there is no budget as it opens, and asks again", async () => {
  const snapshot = vi.fn().mockRejectedValue(new NoBudget({ ...GONE, code: "no_budget" }));
  snapshot.mockRejectedValueOnce(new Error("There is no answer."));
  const tell = vi.fn();
  // The rules never come, so the page never opens.
  vi.stubGlobal("fetch", () => new Promise(() => {}));
  void openStore({ ...httpServer, snapshot }, "kanz.wasm", tell);
  await vi.advanceTimersByTimeAsync(0);
  expect(tell).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(250);
  expect(tell).toHaveBeenLastCalledWith(GONE);
  await vi.advanceTimersByTimeAsync(500);
  expect(snapshot).toHaveBeenCalledTimes(3);
});
