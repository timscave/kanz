import { compile, Rules } from "./rules";
import { Store } from "./Store";
import { type Loaded, type Server, waitBefore } from "./server";

/** The first snapshot. A server that is still starting has it a moment later. */
async function firstSnapshot(server: Server): Promise<Loaded> {
  for (let tries = 1; ; tries += 1) {
    try {
      return await server.snapshot();
    } catch {
      await new Promise((done) => setTimeout(done, waitBefore(tries)));
    }
  }
}

/** Loads the rules and the budget side by side. */
export async function openStore(server: Server, module: string): Promise<Store> {
  const [rules, snapshot] = await Promise.all([
    compile(module).then((compiled) => Rules.start(compiled)),
    firstSnapshot(server),
  ]);
  return new Store(rules, server, snapshot);
}
