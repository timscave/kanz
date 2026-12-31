import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider } from "react-router";
import { expect, test, vi } from "vitest";
import { accounts } from "../gallery/sample";
import { routes } from "../routes";
import { StoreContext } from "../store/context";
import { openSample, press } from "../test/page";
import { EMPTY_FRAME, FrameContext, type FrameData } from "./FrameData";

const FRAME: FrameData = { ...EMPTY_FRAME, accounts, toDo: 9 };

/** The screens on the sample budget, in a frame that the test gives. */
async function open(at: string, frame: Partial<FrameData> = {}) {
  const { store } = await openSample();
  const router = createMemoryRouter(routes, { initialEntries: [at] });
  render(
    <StoreContext value={store}>
      <FrameContext value={{ ...FRAME, ...frame }}>
        <RouterProvider router={router} />
      </FrameContext>
    </StoreContext>,
  );
  return router;
}
const title = (name: string) => screen.findByRole("heading", { level: 1, name });
const current = () =>
  screen
    .getAllByRole("link")
    .filter((link) => link.getAttribute("aria-current") === "page")
    .map((link) => link.textContent);

test.each([
  ["/", "Tuesday 15 December", "Home9 to do"],
  ["/budget/2026-12", "December 2026", "Budget"],
  ["/spending", "Spending", "Spending"],
  ["/goals", "Goals", "Goals"],
  ["/reports", "Reports", "Reports"],
  ["/history", "History", "History"],
  ["/accounts/1", "Cash", "Cash 1\u202f750.00"],
  ["/settings/accounts", "Settings", "Settings"],
])("%s shows %s and is the one lit in the sidebar", async (at, name, link) => {
  await open(at);
  await title(name);
  expect(current()).toEqual([link]);
});

test("the sidebar has the six screens, the accounts with their balances, and Settings", async () => {
  await open("/");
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
  await open("/", { ...calls, undo: "Assigned 500.00 to Groceries" });
  await user.keyboard("gb");
  await title("December 2026");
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
  await open("/gallery/budget");
  await title("December 2026");
  act(() => void fireEvent.keyDown(document.body, { key: "ArrowDown" }));
  expect(document.activeElement?.getAttribute("data-row")).toBe("Rent");
});

test("a notice shows what was done, with Undo", async () => {
  const user = userEvent.setup();
  const onUndo = vi.fn();
  const did = "Assigned 500.00 to Groceries";
  await open("/", { notice: { id: 1, did, onUndo } });
  const notice = screen.getByRole("status");
  expect(notice.textContent).toContain(did);
  await press(user, within(notice).getByRole("button", { name: "Undo" }));
  expect(onUndo).toHaveBeenCalledOnce();
});

/** The sidebar of a narrow window. The button is there in every window here, as there are no styles. */
async function openSidebar(frame: Partial<FrameData> = {}) {
  const user = userEvent.setup();
  await open("/", { onAddAccount: vi.fn(), ...frame });
  await title("Tuesday 15 December");
  const button = screen.getByRole("button", { name: "Accounts" });
  await user.click(button);
  const isOpen = () => button.getAttribute("aria-expanded") === "true";
  expect(isOpen()).toBe(true);
  return { user, button, isOpen };
}

test("the strip of a narrow window opens the sidebar at its accounts, and Esc closes it", async () => {
  const { user, button, isOpen } = await openSidebar();
  expect(document.activeElement?.textContent).toMatch(/^Cash/);
  await user.keyboard("{Escape}");
  expect(isOpen()).toBe(false);
  expect(document.activeElement).toBe(button);
});

test("an account closes the sidebar that is open, and its button is the one lit", async () => {
  const { user, button, isOpen } = await openSidebar();
  await user.keyboard("{Enter}");
  await title("Cash");
  expect(isOpen()).toBe(false);
  expect(document.activeElement).toBe(button);
  expect(button.getAttribute("aria-current")).toBe("true");
});

test("Add account closes it first, so the focus has a place to come back to", async () => {
  const onAddAccount = vi.fn(() => document.activeElement?.textContent);
  const { user, isOpen } = await openSidebar({ onAddAccount });
  await user.click(screen.getByRole("button", { name: "Add account" }));
  expect(isOpen()).toBe(false);
  expect(onAddAccount).toHaveReturnedWith("Accounts");
});

test("a press outside of it closes it, and so does the focus that leaves", async () => {
  const { user, button, isOpen } = await openSidebar();
  await user.click(screen.getByRole("heading", { level: 1 }));
  expect(isOpen()).toBe(false);
  await user.click(button);
  act(() => screen.getByRole("button", { name: "Add transaction" }).focus());
  expect(isOpen()).toBe(false);
});
