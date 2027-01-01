import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, test } from "vitest";
import { SYNCS } from "../../mock/syncing";
import { median, withinBudget } from "../../test/budget";
import { openApp } from "../../test/page";

const MANY = 2000;
const lines = () => document.querySelectorAll('[aria-label="Conflicts"] [data-row]');

test("a long list draws the lines in view only, and opens one at once", async () => {
  const { server, router } = await openApp("/");
  act(() => server.follows.is({ ...SYNCS.connected, conflicts: MANY }));
  await act(() => router.navigate("/conflicts"));
  await waitFor(() => expect(lines().length).toBeGreaterThan(20));
  expect(lines().length).toBeLessThan(60);
  screen.getByText(String(MANY));

  await withinBudget("Opening a conflict in a long list", 50, async () => {
    const times: number[] = [];
    for (let at = 0; at < 12; at += 1) {
      const line = lines()[at];
      if (!line) throw new Error("The list is too short.");
      const before = performance.now();
      await act(async () => void fireEvent.click(line));
      times.push(performance.now() - before);
    }
    return median(times.slice(2));
  });
  expect(document.querySelector("section.drawer")).not.toBeNull();
});
