import { readFileSync } from "node:fs";
import { render } from "@testing-library/react";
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

/** The store of the mock mode, on a sample budget of its own, or on one that was not started. */
export async function openSample(budget: "sample" | "new" = "sample"): Promise<Sample> {
  const empty = { start: NO_BUDGET, transactions: [], changes: [] };
  const sample = await sampleStore(await mockModule(), budget === "new" ? empty : undefined);
  onTestFinished(() => sample.store.close());
  return sample;
}

/** The whole app at an address, on the sample budget or on one that was not started. */
export async function openApp(at: string, budget: "sample" | "new" = "sample") {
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
