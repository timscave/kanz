/* `kanz mcp`, spoken to as an assistant does: one message on each line. */
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { kanz } from "./app.mjs";

/** An assistant with the budget of `env`. `call` answers what a tool did, or throws its refusal. */
export async function assistant(env) {
  const child = spawn(kanz, ["mcp"], { env, stdio: ["pipe", "pipe", "inherit"] });
  const waiting = new Map();
  createInterface({ input: child.stdout }).on("line", (line) => {
    const message = JSON.parse(line);
    waiting.get(message.id)?.(message);
    waiting.delete(message.id);
  });
  const gone = new Promise((_, fail) => {
    child.once("exit", (code) => fail(new Error(`kanz mcp ended with ${code}`)));
  });
  gone.catch(() => {});

  let asked = 0;
  const send = (message) =>
    child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
  const ask = async (method, params) => {
    asked += 1;
    const id = asked;
    const answer = new Promise((done) => waiting.set(id, done));
    send({ id, method, params });
    const { error, result } = await Promise.race([answer, gone]);
    assert.equal(error, undefined, `${method}: ${JSON.stringify(error)}`);
    return result;
  };
  await ask("initialize", {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "e2e", version: "1" },
  });
  send({ method: "notifications/initialized" });

  return {
    async call(name, input = {}) {
      const result = await ask("tools/call", { name, arguments: input });
      assert(!result.isError, `${name} ${JSON.stringify(input)}: ${result.content?.[0]?.text}`);
      return result.structuredContent;
    },
    async leave() {
      const ended = new Promise((done) => child.once("exit", done));
      child.stdin.end();
      await ended;
    },
  };
}
