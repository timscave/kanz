import fc from "fast-check";
import { describe, expect, it } from "vitest";
import { Connection, MISSES, PAUSES, STEADY_MS, type State } from "../src/connection.ts";
import type { Server } from "../src/server.ts";

const settle = () => new Promise<void>((resolve) => setImmediate(resolve));

/** A server whose process the test ends. */
class FakeServer implements Server {
  readonly info = { pid: 1, url: "http://127.0.0.1:1", token: "t", version: "1.0.0" };
  readonly owned = true;
  stopped = false;
  answers = true;
  dead = false;
  #exit: (said: string) => void = () => {};
  onExit(listener: (said: string) => void): void {
    this.#exit = listener;
  }
  gone(): boolean {
    return this.dead;
  }
  async stop(): Promise<void> {
    this.stopped = true;
  }
  die(): void {
    this.answers = false;
    this.dead = true;
    this.#exit("out of memory");
  }
}

/** A connection whose attempts the test resolves or refuses one by one. */
function harness() {
  const states: State["kind"][] = [];
  const servers: FakeServer[] = [];
  const attempts: { succeed(): void; fail(message: string): void }[] = [];
  const pauses: number[] = [];
  const clock = { now: 0 };
  const connection = new Connection({
    connect: () =>
      new Promise<Server>((resolve, reject) => {
        attempts.push({
          succeed() {
            const server = new FakeServer();
            servers.push(server);
            resolve(server);
          },
          fail: (message) => reject(new Error(message)),
        });
      }),
    healthy: async (info) => servers.some((server) => server.info === info && server.answers),
    changed: (state) => states.push(state.kind),
    pause: async (ms) => pauses.push(ms),
    now: () => clock.now,
  });
  return { connection, states, servers, attempts, pauses, clock };
}

async function connected() {
  const test = harness();
  test.connection.start();
  await settle();
  test.attempts[0]?.succeed();
  await settle();
  return test;
}

describe("the connection to the server", () => {
  it("connects once, however often it is started", async () => {
    const { connection, states, attempts } = await connected();
    connection.start();
    connection.retry();
    await settle();
    expect(states).toEqual(["connecting", "connected"]);
    expect(attempts).toHaveLength(1);
  });

  it("holds requests until the server is there", async () => {
    const { connection, attempts } = harness();
    const early = connection.server();
    connection.start();
    const late = connection.server();
    await settle();
    attempts[0]?.succeed();
    expect((await early)?.token).toBe("t");
    expect(await late).toBe(await connection.server());
  });

  it("lets go of them when there will be none", async () => {
    const { connection, attempts } = harness();
    connection.start();
    const held = connection.server();
    await settle();
    attempts[0]?.fail("no");
    expect(await held).toBeNull();
    expect(await connection.server()).toBeNull();
  });
});

describe("a lost server", () => {
  it("is brought back twice, after a pause, and then the app says so", async () => {
    const { connection, servers, attempts, pauses } = await connected();
    for (const [index] of PAUSES.entries()) {
      servers.at(-1)?.die();
      expect(connection.state.kind).toBe("connecting");
      await settle();
      expect(pauses).toEqual(PAUSES.slice(0, index + 1));
      attempts.at(-1)?.succeed();
      await settle();
      expect(connection.state.kind).toBe("connected");
    }
    servers.at(-1)?.die();
    await settle();
    expect(connection.state).toMatchObject({ kind: "failed" });
    expect(connection.state).toHaveProperty("message", expect.stringContaining("out of memory"));
    expect(attempts).toHaveLength(1 + PAUSES.length);
  });

  it("counts a restart that fails as one of them", async () => {
    const { connection, servers, attempts } = await connected();
    servers[0]?.die();
    await settle();
    attempts[1]?.fail("no");
    await settle();
    expect(connection.state.kind).toBe("connecting");
    attempts[2]?.fail("still no");
    await settle();
    expect(connection.state).toEqual({ kind: "failed", message: "still no" });
  });

  it("gets all its restarts again once it has run for a while, or when asked", async () => {
    const { connection, servers, attempts, pauses, clock } = await connected();
    for (let times = 0; times < 5; times += 1) {
      clock.now += STEADY_MS;
      servers.at(-1)?.die();
      await settle();
      attempts.at(-1)?.succeed();
      await settle();
    }
    expect(pauses).toEqual(Array(5).fill(PAUSES[0]));

    for (let times = 0; times < 2; times += 1) {
      servers.at(-1)?.die();
      await settle();
      attempts.at(-1)?.fail("no");
      await settle();
    }
    expect(connection.state.kind).toBe("failed");
    connection.retry();
    await settle();
    attempts.at(-1)?.succeed();
    await settle();
    servers.at(-1)?.die();
    expect(connection.state.kind).toBe("connecting");
  });

  it("is noticed at the first check when its process is gone", async () => {
    const { connection, servers } = await connected();
    Object.assign(servers[0] as FakeServer, { answers: false, dead: true });
    await connection.check();
    expect(connection.state.kind).toBe("connecting");
  });

  it("is given a few tries when it only stopped answering, and then stopped", async () => {
    const { connection, servers } = await connected();
    const server = servers[0] as FakeServer;
    server.answers = false;
    for (let miss = 1; miss < MISSES; miss += 1) await connection.check();
    server.answers = true;
    await connection.check();
    expect(connection.state.kind).toBe("connected");
    server.answers = false;
    for (let miss = 0; miss < MISSES; miss += 1) await connection.check();
    expect(connection.state.kind).toBe("connecting");
    expect(server.stopped).toBe(true);
  });
});

describe("closing", () => {
  it("stops a server that only came up afterwards", async () => {
    const { connection, servers, attempts, states } = harness();
    connection.start();
    await settle();
    const closed = connection.close();
    attempts[0]?.succeed();
    await closed;
    expect(servers[0]?.stopped).toBe(true);
    expect(states).toEqual(["connecting", "closed"]);
  });

  it("leaves no server running, whatever happened before in whatever order", async () => {
    const step = fc.constantFrom(
      "start",
      "retry",
      "succeed",
      "fail",
      "die",
      "hang",
      "check",
      "close",
    );
    await fc.assert(
      fc.asyncProperty(fc.array(step, { maxLength: 30 }), async (steps) => {
        const { connection, servers, attempts, states } = harness();
        let answered = 0;
        for (const action of steps) {
          const last = servers.at(-1);
          if (action === "start") connection.start();
          else if (action === "retry") connection.retry();
          else if (action === "succeed") attempts[answered++]?.succeed();
          else if (action === "fail") attempts[answered++]?.fail("no");
          else if (action === "die") last?.die();
          else if (action === "hang") Object.assign(last ?? {}, { answers: false });
          else if (action === "check") await connection.check();
          else void connection.close();
          await settle();
          answered = Math.min(answered, attempts.length);
          // At most one attempt is ever waiting, and only while connecting or closed.
          expect(attempts.length - answered).toBeLessThanOrEqual(1);
          const { kind } = connection.state;
          if (attempts.length > answered) expect(["connecting", "closed"]).toContain(kind);
          else expect(kind).not.toBe("connecting");
        }
        const closed = connection.close();
        for (const attempt of attempts.slice(answered)) attempt.succeed();
        await closed;
        await settle();
        expect(connection.state.kind).toBe("closed");
        expect(states.indexOf("closed")).toBe(states.length - 1);
        expect(servers.filter((server) => server.answers && !server.stopped)).toEqual([]);
        expect(await connection.server()).toBeNull();
      }),
      { numRuns: 300 },
    );
  });
});
