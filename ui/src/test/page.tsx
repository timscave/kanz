import { readFileSync } from "node:fs";
import { render } from "@testing-library/react";
import type { UserEvent } from "@testing-library/user-event";
import type { ReactNode } from "react";
import { createMemoryRouter, MemoryRouter } from "react-router";
import { onTestFinished } from "vitest";
import { App } from "../App";
import { NO_BUDGET } from "../mock/empty";
import type { MockServer } from "../mock/MockServer";
import { sampleStore } from "../mock/sample";
import { routes } from "../routes";
import { StoreContext } from "../store/context";
import type { Store } from "../store/Store";

// Its address is a page's in jsdom, so the file is found from here. `vite.config.ts` built it.
const FILE = `${import.meta.dirname}/../../wasm/kanz-mock.wasm`;
let compiled: Promise<WebAssembly.Module> | undefined;

/** The module with the rules and the stand-in for the server, compiled once for a test file. */
export const mockModule = (): Promise<WebAssembly.Module> => {
  compiled ??= WebAssembly.compile(readFileSync(FILE));
  return compiled;
};

interface Sample {
  readonly store: Store;
  readonly server: MockServer;
}

/** The sample, one that was not started, or one with an account and nothing else. */
type Budget = "sample" | "new" | "started";

/** The store of the mock mode, on a budget of its own. */
export async function openSample(budget: Budget = "sample"): Promise<Sample> {
  const empty = { start: NO_BUDGET, transactions: [], changes: [] };
  const sample = await sampleStore(await mockModule(), budget === "sample" ? undefined : empty);
  onTestFinished(() => sample.store.close());
  if (budget === "started") {
    const account = { name: "Current account", kind: "current", balance: 5000 } as const;
    await sample.store.run("start_budget", { currency: "MAD", account });
  }
  return sample;
}

/** The whole app at an address, on the sample budget or another. */
export async function openApp(at: string, budget: Budget = "sample") {
  const sample = await openSample(budget);
  const router = createMemoryRouter(routes, { initialEntries: [at] });
  return { ...sample, router, ...render(<App router={router} store={sample.store} />) };
}

/** One component on the sample budget, without the frame. */
export async function renderOnSample(element: ReactNode) {
  const sample = await openSample();
  const around = ({ children }: { readonly children: ReactNode }) => (
    <StoreContext value={sample.store}>
      <MemoryRouter>{children}</MemoryRouter>
    </StoreContext>
  );
  return { ...sample, ...render(element, { wrapper: around }) };
}

let clock = 0;

/**
 * Presses a button that somebody has looked at for a while. One that has just come takes no click of the
 * pointer: `useMeant`. The page's clock stands still from then until the next `press`, so a `user.click`
 * after it is made in the same moment, however long a busy computer takes to come to it.
 */
export async function press(user: UserEvent, button: Element) {
  clock = Math.max(clock, performance.now()) + 60_000;
  performance.now = () => clock;
  await user.click(button);
}
