import type { Problem } from "../api/generated";
import { compile, Rules } from "./rules";
import { Store } from "./Store";
import { type Loaded, NoBudget, type Server, waitBefore } from "./server";

/** Told while the server is there and has no budget. */
type Tell = (problem: Problem) => void;

/** The first snapshot. A server that is still starting has it a moment later. */
async function firstSnapshot(server: Server, tell: Tell): Promise<Loaded> {
  for (let tries = 1; ; tries += 1) {
    try {
      return await server.snapshot();
    } catch (error) {
      if (error instanceof NoBudget) tell(error.problem);
      await new Promise((done) => setTimeout(done, waitBefore(tries)));
    }
  }
}

/** Loads the rules and the budget side by side. */
export async function openStore(server: Server, module: string, tell: Tell): Promise<Store> {
  const [rules, snapshot] = await Promise.all([
    compile(module).then((compiled) => Rules.start(compiled)),
    firstSnapshot(server, tell),
  ]);
  return new Store(rules, server, snapshot);
}
