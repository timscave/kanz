import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { createMemoryRouter } from "react-router";
import { beforeAll, beforeEach, expect, test } from "vitest";
import { App } from "../App";
import { routes } from "../routes";
import { Rules } from "../store/rules";
import { Store } from "../store/Store";
import { median, withinBudget } from "../test/budget";
import { largeBudget } from "../test/large";
import type { Network } from "../test/Network";
import { mockModule } from "../test/page";

const FRAME = 16;
/** Up to here a person takes an answer as immediate. */
const AT_ONCE = 100;
const CATEGORY = "Category 7 of the budget";

let network: Network;
let bytes: Uint8Array;
beforeAll(async () => {
  network = await largeBudget();
  bytes = new TextEncoder().encode(JSON.stringify({ ...network.now(), today: "2026-12-15" }));
}, 60_000);
beforeEach(() => localStorage.clear());

/** The whole app on five years of 60 categories. */
async function open(at: string) {
  const store = new Store(await Rules.start(await mockModule()), network, bytes);
  const router = createMemoryRouter(routes, { initialEntries: [at] });
  render(<App router={router} store={store} />);
  await screen.findByRole("heading", { level: 1 });
}

/** How long it takes until what the step brings is drawn. */
const timed = async (step: () => void, drawn: () => HTMLElement | null) => {
  const before = performance.now();
  await act(async () => step());
  const took = performance.now() - before;
  expect(drawn()).not.toBeNull();
  return took;
};

test("from one screen to another", async () => {
  await open("/");
  const sidebar = within(screen.getByRole("navigation", { name: "Screens" }));
  const go = (name: string) => () => {
    fireEvent.click(sidebar.getByRole("link", { name }));
  };
  const screens = ["Budget", "Goals", "Reports", "Spending", "History"];
  const title = (name: string) => ({ level: 1, name: name === "Budget" ? /2026/ : name });
  // The first time a screen is opened, its file is loaded.
  for (const name of screens) {
    await act(async () => go(name)());
    await screen.findByRole("heading", title(name));
  }
  for (const name of screens) {
    await withinBudget(`To ${name}`, AT_ONCE, async () => {
      const times: number[] = [];
      for (let at = 0; at < 9; at += 1) {
        await act(async () => go(name === "Goals" ? "Budget" : "Goals")());
        times.push(await timed(go(name), () => screen.queryByRole("heading", title(name))));
      }
      return median(times.slice(2));
    });
  }
});

test("a category that opens in the band", async () => {
  await open("/budget/2026-12");
  const row = await screen.findByRole("button", { name: new RegExp(`^${CATEGORY}`) });
  await withinBudget("Opening the band", AT_ONCE, async () => {
    const times: number[] = [];
    for (let at = 0; at < 15; at += 1) {
      const band = () => screen.queryByRole("region", { name: new RegExp(CATEGORY) });
      times.push(await timed(() => void fireEvent.click(row), band));
      await act(async () => void fireEvent.keyDown(document.body, { key: "Escape" }));
    }
    return median(times.slice(3));
  });
});

test("a letter in the search of Spending", async () => {
  await open("/spending");
  const field = await screen.findByRole("searchbox", { name: /^Search payee/ });
  await withinBudget("A letter in the search of Spending", FRAME, async () => {
    const times = Array.from({ length: 35 }, (_, at) => {
      const before = performance.now();
      fireEvent.change(field, { target: { value: "payee 12".slice(0, (at % 8) + 1) } });
      return performance.now() - before;
    });
    return median(times.slice(5));
  });
});
