import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { expect, test } from "vitest";
import { StoreContext } from "../../store/context";
import { Rules } from "../../store/rules";
import { Store } from "../../store/Store";
import { median, withinBudget } from "../../test/budget";
import { largeBudget } from "../../test/large";
import { mockModule } from "../../test/page";
import { Search } from "./Search";

const FRAME = 16;

test("a letter typed in Search is drawn within a frame, on the large sample", async () => {
  const network = await largeBudget();
  const bytes = new TextEncoder().encode(JSON.stringify(network.now()));
  const store = new Store(await Rules.start(await mockModule()), network, bytes);
  render(
    <StoreContext value={store}>
      <MemoryRouter>
        <Search onClose={() => {}} />
      </MemoryRouter>
    </StoreContext>,
  );
  const field = screen.getByRole("combobox");
  await withinBudget("A letter in Search", FRAME, async () => {
    const times = Array.from({ length: 45 }, (_, at) => {
      const value = "titles 1"[at % 8] + String(at % 5);
      const before = performance.now();
      fireEvent.change(field, { target: { value } });
      return performance.now() - before;
    });
    return median(times.slice(5));
  });
  fireEvent.change(field, { target: { value: "category 1" } });
  expect(screen.getAllByRole("option").length).toBeGreaterThan(5);
  store.close();
}, 60_000);
