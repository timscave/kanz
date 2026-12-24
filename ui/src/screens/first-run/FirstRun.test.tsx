import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test } from "vitest";
import { openApp } from "../../test/page";

const field = (name: string) => screen.getByLabelText<HTMLInputElement>(name);

test("a new budget is started from the keyboard, and Home is there at once", async () => {
  const user = userEvent.setup();
  const { store } = await openApp("/", "new");
  expect(document.activeElement).toBe(field("Name"));
  await user.keyboard("Everyday account{Tab}2500.50{Enter}");
  await screen.findByRole("heading", { level: 1, name: "Tuesday 15 December" });
  expect(screen.getByRole("link", { name: /Everyday account/ }).textContent).toContain(
    "2\u202f500.50",
  );
  await waitFor(() => expect(store.waiting()).toBe(0));
  expect(store.status().version).toBe(1);
});

test("the amount is read in the format that was just chosen", async () => {
  const user = userEvent.setup();
  await openApp("/", "new");
  await user.click(field("Currency"));
  await user.keyboard("euro{Enter}");
  expect(field("Currency").value).toBe("EUR, euro");
  await user.click(field("Numbers"));
  await user.keyboard("1.234,56{Enter}");
  await user.type(field("What is in it today"), "1.234,56");
  await user.click(screen.getByRole("button", { name: "Start budgeting" }));
  const accounts = within(await screen.findByRole("navigation", { name: "Accounts" }));
  const account = accounts.getByRole("link", { name: /Current account/ });
  expect(account.textContent).toContain("1.234,56");
});

test("what is wrong is told at its field after a try, and goes once it is right", async () => {
  const user = userEvent.setup();
  await openApp("/", "new");
  await user.clear(field("Name"));
  await user.type(field("What is in it today"), "a lot");
  expect(screen.queryByRole("alert")).toBeNull();
  await user.keyboard("{Enter}");
  expect(field("Name").getAttribute("aria-invalid")).toBe("true");
  await user.type(field("Name"), "Cash");
  expect(field("Name").getAttribute("aria-invalid")).toBeNull();
  expect(screen.getByRole("alert").textContent).toMatch(/is not an amount/);
  await user.clear(field("What is in it today"));
  expect(screen.queryByRole("alert")).toBeNull();
  await user.keyboard("{Enter}");
  await screen.findByRole("heading", { level: 1, name: "Tuesday 15 December" });
});
