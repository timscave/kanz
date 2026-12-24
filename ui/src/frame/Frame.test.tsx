import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter } from "react-router";
import { expect, test, vi } from "vitest";
import { App } from "../App";
import { accounts } from "../mock/sample";
import { routes } from "../routes";
import { EMPTY_FRAME, type FrameData } from "./FrameData";

const FRAME: FrameData = { ...EMPTY_FRAME, accounts, toDo: 9 };

function open(at: string, frame: Partial<FrameData> = {}) {
  const router = createMemoryRouter(routes, { initialEntries: [at] });
  render(<App router={router} frame={{ ...FRAME, ...frame }} />);
  return router;
}
const title = (name: string) => screen.findByRole("heading", { level: 1, name });
const current = () =>
  screen
    .getAllByRole("link")
    .filter((link) => link.getAttribute("aria-current") === "page")
    .map((link) => link.textContent);

test.each([
  ["/", "Home", "Home9 to do"],
  ["/budget/2026-12", "Budget", "Budget"],
  ["/spending", "Spending", "Spending"],
  ["/goals", "Goals", "Goals"],
  ["/reports", "Reports", "Reports"],
  ["/history", "History", "History"],
  ["/accounts/4", "Car loan", "Car loan \u221248\u202f500.00"],
  ["/settings/accounts", "Settings", "Settings"],
])("%s shows %s and is the one lit in the sidebar", async (at, name, link) => {
  open(at);
  await title(name);
  expect(current()).toEqual([link]);
});

test("the sidebar has the six screens, the accounts with their balances, and Settings", () => {
  open("/");
  const links = (name: string) =>
    within(screen.getByRole("navigation", { name }))
      .getAllByRole("link")
      .map((link) => link.textContent);
  expect(links("Screens")).toEqual([
    "Home9 to do",
    "Budget",
    "Spending",
    "Goals",
    "Reports",
    "History",
  ]);
  expect(links("Accounts")).toHaveLength(6);
  expect(links("Accounts")[0]).toBe("Cash 1\u202f750.00");
});

test("G and a letter go to a screen, and the other keys do what the buttons do", async () => {
  const user = userEvent.setup();
  const calls = { onSearch: vi.fn(), onAddTransaction: vi.fn(), onUndo: vi.fn(), onRedo: vi.fn() };
  open("/", { ...calls, undo: "Assigned 500.00 to Groceries" });
  await user.keyboard("gb");
  await title("Budget");
  await user.keyboard("gy");
  await title("History");
  await user.keyboard("n{Control>}kz{Shift>}z{/Shift}{/Control}");
  expect(calls.onAddTransaction).toHaveBeenCalledOnce();
  expect(calls.onSearch).toHaveBeenCalledOnce();
  expect(calls.onUndo).toHaveBeenCalledOnce();
  expect(calls.onRedo).not.toHaveBeenCalled();
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Redo" }).disabled).toBe(true);
  await user.click(screen.getByRole("button", { name: "Undo" }));
  expect(calls.onUndo).toHaveBeenCalledTimes(2);
});

test("Down goes from the page into its list", async () => {
  open("/gallery/budget");
  await title("December 2026");
  act(() => void fireEvent.keyDown(document.body, { key: "ArrowDown" }));
  expect(document.activeElement?.getAttribute("data-row")).toBe("");
});

test("a notice shows what was done, with Undo", async () => {
  const user = userEvent.setup();
  const onUndo = vi.fn();
  const did = "Assigned 500.00 to Groceries";
  open("/", { notice: { id: 1, did }, undo: did, onUndo });
  const notice = screen.getByRole("status");
  expect(notice.textContent).toContain(did);
  await user.click(within(notice).getByRole("button", { name: "Undo" }));
  expect(onUndo).toHaveBeenCalledOnce();
});
