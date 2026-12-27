#!/usr/bin/env node
/*
 * A stand-in for `kanz serve`, for the tests and `npm run smoke -- --fake`. It keeps the contract of
 * docs/architecture/server.md for finding, starting and stopping, and has a few routes of its own to
 * look at the shell from the other side. A file named `broken` in the data directory makes it fail to
 * start, and one named `slow` makes it late. It has the app's version, or the one in
 * `KANZ_FAKE_VERSION`.
 *
 * `service bring` is what the app asks of the service. The file `service.json` in the data directory
 * says what becomes of it: `starts`, `silent` when it never answers, or `refuses`.
 */
import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import {
  existsSync,
  linkSync,
  mkdirSync,
  openSync,
  readFileSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const version =
  process.env.KANZ_FAKE_VERSION ??
  JSON.parse(readFileSync(join(import.meta.dirname, "../package.json"), "utf8")).version;

const [command, ...rest] = process.argv.slice(2);
const at = rest.indexOf("--data-dir");
const data = at >= 0 ? rest[at + 1] : process.env.KANZ_DATA_DIR;
if (command === "service" && rest[0] === "bring") {
  const read = (name) => JSON.parse(readFileSync(join(data, name), "utf8"));
  const { does } = read("service.json");
  if (does === "refuses") {
    console.error(JSON.stringify({ message: "It was refused.", next: "Do this." }));
    process.exit(1);
  }
  if (does === "starts") {
    if (existsSync(join(data, "server.json"))) process.kill(read("server.json").pid, "SIGTERM");
    while (existsSync(join(data, "kanz.lock"))) await sleep(10);
    const args = ["serve", "--data-dir", data];
    spawn(process.argv[1], args, { stdio: "ignore", detached: true }).unref();
  }
  console.log(JSON.stringify({ service: true }));
  process.exit(0);
}
if (command !== "serve" || !data) {
  console.error("usage: kanz serve --data-dir <directory>");
  process.exit(2);
}
mkdirSync(data, { recursive: true });

if (existsSync(join(data, "broken"))) {
  console.error("broken on purpose");
  process.exit(1);
}

const lock = join(data, "kanz.lock");
const holder = () => {
  try {
    const pid = Number(readFileSync(lock, "utf8"));
    process.kill(pid, 0);
    return pid;
  } catch {
    return null;
  }
};
// Of one that was killed.
if (existsSync(lock) && holder() === null) rmSync(lock, { force: true });
// A link is made whole or not at all, so of two that start at once one has it.
const mine = `${lock}.${process.pid}`;
writeFileSync(mine, String(process.pid));
try {
  linkSync(mine, lock);
} catch {
  rmSync(mine);
  console.error(`another server (pid ${holder()}) has this data directory`);
  process.exit(3);
}
// Open as long as it runs, as the lock of the real one.
openSync(lock, "r");
rmSync(mine);
if (existsSync(join(data, "slow"))) await sleep(500);

const token = randomBytes(24).toString("hex");
let streams = 0;

function events(request, response) {
  streams += 1;
  let id = Number(request.headers["last-event-id"] ?? 0);
  response.writeHead(200, { "content-type": "text/event-stream" });
  const send = () => {
    id += 1;
    response.write(`event: change\nid: ${id}\ndata: {"version": ${id}}\n\n`);
  };
  send();
  const timer = setInterval(send, 100);
  response.on("close", () => {
    clearInterval(timer);
    streams -= 1;
  });
}

const server = createServer(async (request, response) => {
  const { pathname } = new URL(request.url, "http://localhost");
  const json = (status, body, headers = {}) => {
    response.writeHead(status, { "content-type": "application/json", ...headers });
    response.end(JSON.stringify(body));
  };
  if (pathname === "/health") return json(200, { app: "kanz", version, pid: process.pid });
  if (request.headers.authorization !== `Bearer ${token}`) return json(401, { code: "no_token" });
  if (pathname === "/v1/events") return events(request, response);
  if (pathname === "/v1/snapshot") {
    return json(200, { version: 1, today: "2026-12-15", snapshot: {} });
  }
  if (pathname === "/v1/streams") return json(200, { streams });
  if (pathname === "/v1/nothing") return response.writeHead(204).end();
  if (pathname === "/v1/export") {
    return json(
      200,
      { exported: true },
      { "content-disposition": 'attachment; filename="k.json"' },
    );
  }
  if (pathname === "/v1/echo") {
    let body = "";
    for await (const chunk of request) body += chunk;
    const { method, url, headers } = request;
    return json(200, { method, url, headers, body }, { "x-token": `it is ${token}` });
  }
  json(404, { code: "not_found" });
});

server.listen(0, "127.0.0.1", () => {
  const { port } = server.address();
  const { dev, ino } = statSync(data, { bigint: true });
  const url = `http://127.0.0.1:${port}`;
  const info = { pid: process.pid, port, url, token, version, folder: `${dev}:${ino}` };
  const path = join(data, "server.json");
  writeFileSync(`${path}.new`, JSON.stringify(info), { mode: 0o600 });
  renameSync(`${path}.new`, path);
});

process.on("SIGTERM", () => {
  rmSync(join(data, "server.json"), { force: true });
  rmSync(lock, { force: true });
  process.exit(0);
});
