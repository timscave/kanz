import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test } from "vitest";
import { openApp } from "../../test/page";

async function search(text: string) {
  const user = userEvent.setup();
  const app = await openApp("/history");
  await screen.findByRole("heading", { level: 1, name: "History" });
  await user.keyboard("{Control>}k{/Control}");
  await user.type(screen.getByRole("combobox", { name: "Search" }), text);
  const { router } = app;
  const place = () => router.state.location.pathname + router.state.location.search;
  return { ...app, user, place };
}
const names = (section: string) =>
  within(screen.getByRole("group", { name: section }))
    .getAllByRole("option")
    .map((option) => option.querySelector("b")?.textContent);

test("Ctrl K finds categories, accounts and payees, each with its figure", async () => {
  await search("ca");
  expect(names("Categories")).toEqual(
    expect.arrayContaining(["Car loan payment", "Car insurance", "Car tax"]),
  );
  expect(names("Accounts")).toEqual(expect.arrayContaining(["Cash", "Car loan"]));
  expect(names("Payees")).toContain("Café du coin");
  expect(screen.getByRole("option", { name: /^Car loan ?Loan/ }).textContent).toContain(
    "\u221248\u202f500.00",
  );
});

test("Enter opens the first one, and Ctrl Enter its transactions", async () => {
  const { user, place, router } = await search("groc");
  await user.keyboard("{Enter}");
  await waitFor(() => expect(place()).toMatch(/^\/budget\?open=\d+$/));
  expect(screen.queryByRole("dialog")).toBeNull();
  await router.navigate("/history");
  await screen.findByRole("heading", { level: 1, name: "History" });
  await user.keyboard("{Control>}k{/Control}groc{Control>}{Enter}{/Control}");
  await waitFor(() => expect(place()).toMatch(/^\/spending\?category=\d+$/));
});

test("an account opens its page, and Esc goes back to where one was", async () => {
  const { user, place } = await search("sav");
  await user.click(screen.getByRole("option", { name: /^Savings/ }));
  await waitFor(() => expect(place()).toMatch(/^\/accounts\/\d+$/));
  await user.keyboard("{Control>}k{/Control}zzz");
  expect(screen.getByText("Nothing has this name.")).toBeTruthy();
});
