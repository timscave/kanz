// For `npm run dev`: passes `/v1` on to the `kanz serve` that runs, with its token, as the desktop
// app does. `server.json` is read for each request, since a new server has another port and token.
import { readFileSync, statSync } from "node:fs";
import { request } from "node:http";
import { homedir } from "node:os";
import { join } from "node:path";

const folder = () =>
  process.env.KANZ_DATA_DIR ??
  join(process.env.XDG_DATA_HOME ?? join(homedir(), ".local/share"), "kanz");

function pass(from, to) {
  const lost = (why) => {
    if (to.headersSent) return to.destroy();
    to.writeHead(502, { "content-type": "text/plain" }).end(`${why}\n`);
  };
  let server;
  try {
    server = JSON.parse(readFileSync(join(folder(), "server.json"), "utf8"));
    // A copy of the folder of a server that runs has the file too.
    const { dev, ino } = statSync(folder(), { bigint: true });
    if (server.folder !== `${dev}:${ino}`) throw new Error("It has another folder.");
  } catch {
    return lost("No Kanz server is running. Start one with: cargo run -- serve");
  }
  // The server takes no page of another address: to it, this is the desktop app.
  const { host: _host, origin: _origin, referer: _referer, ...headers } = from.headers;
  const passed = request(
    new URL(from.originalUrl, server.url),
    { method: from.method, headers: { ...headers, authorization: `Bearer ${server.token}` } },
    (answer) => {
      to.writeHead(answer.statusCode, answer.headers);
      answer.on("error", () => to.destroy());
      answer.pipe(to);
    },
  );
  passed.on("error", (error) => lost(error.message));
  to.on("close", () => passed.destroy());
  from.pipe(passed);
}

export const kanzServer = () => ({
  name: "kanz-server",
  configureServer(vite) {
    vite.middlewares.use("/v1", pass);
  },
});
