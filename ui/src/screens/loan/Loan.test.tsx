import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test } from "vitest";
import { openApp } from "../../test/page";

const n = (text: string) => text.replaceAll(/(\d) (?=\d{3})/g, "$1\u202f");
const title = (name: string) => screen.findByRole("heading", { level: 1, name });
const button = (name: string) => screen.getByRole("button", { name });
const field = (name: string) => screen.getByRole("textbox", { name });
const figures = () => document.querySelector(".header-figures")?.textContent;
const page = () => document.querySelector(".page")?.textContent ?? "";
const undo = "{Control>}z{/Control}";

test("a loan with interest has its balance as a curve and in words", async () => {
  await openApp("/accounts/75");
  await title("Car loan");
  expect(figures()).toBe(n("48 500.00 still owed31 500.00 paid of 80 000.006.5% a year"));
  expect(
    screen.getByRole("img", { name: "The balance of the loan from Jul 2024 to Feb 2030" }),
  ).toBeTruthy();
  const rows = within(screen.getByRole("table")).getAllByRole("row");
  expect(rows.map((row) => row.textContent)).toEqual(
    [
      "Jul 202480 000.00",
      expect.stringMatching(/^Jan 2025/),
      expect.stringMatching(/^Jan 2026/),
      "Dec 2026, today48 500.00",
      "Jan 202747 312.71",
      expect.stringMatching(/^Jan 2028/),
      expect.stringMatching(/^Jan 2029/),
      expect.stringMatching(/^Jan 2030/),
      "Feb 20300.00",
    ].map((one) => (typeof one === "string" ? n(one) : one)),
  );
  expect(page()).toContain(n("38 payments, 5 153.48 of interest still to pay"));
});

test("what paying more would change is shown, and becomes the payment", async () => {
  const user = userEvent.setup();
  await openApp("/accounts/75");
  await title("Car loan");
  await user.type(field("Pay more each month"), "500");
  expect(screen.getByRole("status").textContent).toBe(
    n("Paid off Mar 2029, 11 months sooner1 417.95 less interest, at 1 950.00 a month"),
  );
  expect(screen.getByText("with 500.00 more a month")).toBeTruthy();
  await user.click(button("Make it my payment"));
  expect(page()).toContain(n("1 950.00 a month"));
  expect((field("Pay more each month") as HTMLInputElement).value).toBe("");
  expect(document.activeElement).toBe(field("Pay more each month"));
  expect(screen.queryByRole("button", { name: "Make it my payment" })).toBeNull();
  await user.keyboard(undo);
  await waitFor(() => expect(page()).toContain(n("1 450.00 a month")));
});

test("a payment is recorded from the loan, and undone", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/accounts/75");
  await title("Car loan");
  await user.click(button("Record a payment"));
  expect(router.state.location.search).toBe("?open=payment");
  expect(document.activeElement).toBe(field("Amount"));
  // This month's payment is there already, so no amount is offered.
  expect((field("Amount") as HTMLInputElement).value).toBe("");
  const form = within(screen.getByRole("form", { name: "Record a payment" }));
  expect(form.getByText(/^This month’s payment is already recorded/)).toBeTruthy();
  await user.type(field("Amount"), "500");
  await waitFor(() =>
    expect(form.getByRole("status").textContent).toMatch(/^Car loan payment has 0\.00\./),
  );
  await user.click(button("Record"));
  await waitFor(() => expect(figures()).toContain(n("48 000.00 still owed")));
  expect(screen.queryByRole("form")).toBeNull();
  await waitFor(() => expect(document.activeElement).toBe(button("Record a payment")));
  await user.keyboard(undo);
  await waitFor(() => expect(figures()).toContain(n("48 500.00 still owed")));
});

test("a payment larger than the loan is refused in the form", async () => {
  const user = userEvent.setup();
  const { store } = await openApp("/accounts/370?open=payment");
  await title("Family loan");
  const { version } = store.status();
  // What the month asks for is offered.
  expect((field("Amount") as HTMLInputElement).value).toBe(n("2 143.00"));
  await user.clear(field("Amount"));
  await user.type(field("Amount"), "20000{Enter}");
  const form = within(screen.getByRole("form"));
  await waitFor(() =>
    expect(form.getByRole("status").textContent).toBe(
      n("That is more than you owe. Enter 15 000.00 or less."),
    ),
  );
  expect(button("Record").hasAttribute("disabled")).toBe(true);
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("form")).toBeNull();
  expect(store.status().version).toBe(version);
});

test("a payment is a link to its transaction, and all of them are listed", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/accounts/75");
  await title("Car loan");
  const links = await screen.findAllByRole("link", { name: /^Payment from Current account/ });
  expect(links).toHaveLength(4);
  expect(links[0]?.getAttribute("aria-label")).toBe(
    n("Payment from Current account, 5 Dec, 1 450.00"),
  );
  expect(screen.queryByRole("link", { name: /^Interest/ })).toBeNull();
  await user.click(button("All payments and interest, since Jul 2024"));
  expect(router.state.location.search).toBe("?all=yes");
  const all = within(screen.getByRole("list", { name: "Payments" }));
  await waitFor(() => expect(all.getAllByRole("listitem").length).toBeGreaterThan(20));
  await user.click(all.getAllByRole("link")[0] as HTMLElement);
  await waitFor(() => expect(router.state.location.pathname).toBe("/spending"));
  expect(router.state.location.search).toMatch(/^\?open=\d+$/);
});

test("the terms are changed, with what they do to the plan before they are saved", async () => {
  const user = userEvent.setup();
  await openApp("/accounts/75");
  await title("Car loan");
  await user.click(button("Change: Payment"));
  const modal = within(screen.getByRole("dialog", { name: "The terms of Car loan" }));
  expect(document.activeElement).toBe(field("Payment each month"));
  expect(button("Save changes").hasAttribute("disabled")).toBe(true);
  await user.clear(field("Payment each month"));
  await user.type(field("Payment each month"), "1950");
  expect(modal.getByRole("status").textContent).toBe("Paid off Mar 2029, 11 months sooner.");
  await user.clear(field("Day of the month"));
  await user.type(field("Day of the month"), "40");
  expect(modal.getByRole("status").textContent).toBe("The payment day is between 1 and 31.");
  await user.clear(field("Day of the month"));
  await user.type(field("Day of the month"), "12");
  await user.type(field("Owed to"), "The bank");
  await user.click(button("Save changes"));
  expect(screen.queryByRole("dialog", { name: "The terms of Car loan" })).toBeNull();
  expect(document.activeElement).toBe(button("Change: Payment"));
  expect(page()).toContain("On the 12th, from Car loan payment");
  expect(page()).toContain("The bank");
  await user.keyboard(undo);
  await waitFor(() => expect(page()).toContain("On the 5th, from Car loan payment"));
});

test("a payment that does not cover the interest never ends the loan", async () => {
  const { store } = await openApp("/accounts/75");
  await title("Car loan");
  await store.run("set_loan", { loan: 75, payment: 200 });
  await waitFor(() => expect(page()).toContain("200.00 a month does not cover the interest."));
  expect(
    screen.getByRole("img", { name: "The balance of the loan from Jul 2024 to Dec 2026" }),
  ).toBeTruthy();
});

test("a loan without interest has a month to finish by, and another payment can be tried", async () => {
  const user = userEvent.setup();
  await openApp("/accounts/370");
  await title("Family loan");
  expect(figures()).toBe(n("15 000.00 still owed5 000.00 paid of 20 000.00no interest"));
  expect(page()).toContain("643.00 more needed");
  await user.type(field("Pay a set amount instead"), "3000");
  expect(screen.getByRole("status").textContent).toBe(n("Done May 20275 payments of 3 000.00"));

  await user.click(button("Change: Target"));
  const month = screen.getByRole("combobox", { name: "To finish by" });
  expect(document.activeElement).toBe(month);
  await user.clear(month);
  await user.type(month, "dec 2027{Enter}");
  const modal = within(screen.getByRole("dialog", { name: "The target of Family loan" }));
  expect(modal.getByRole("status").textContent).toMatch(/ a month instead of /);
  await user.click(button("Save changes"));
  expect(page()).toContain("to finish by Dec 2027");
  await user.keyboard(undo);
  await waitFor(() => expect(page()).toContain("to finish by Jun 2027"));
});

test("money that was lent comes back as a payment, and the loan is closed and reopened", async () => {
  const user = userEvent.setup();
  await openApp("/accounts/447");
  await title("Lent to a friend");
  expect(figures()).toBe(n("3 000.00 still owed to you0.00 paid back of 3 000.00"));
  expect(screen.queryByRole("button", { name: "Close the loan" })).toBeNull();
  await user.click(button("Record a payment"));
  expect(screen.getByRole("form").querySelector(".hint")).toBeNull();
  await user.type(field("Amount"), "3000{Enter}");
  await user.click(await screen.findByRole("button", { name: "Close the loan" }));
  expect(screen.queryByText(/^It keeps its payments/)).toBeTruthy();
  await user.click(await screen.findByRole("button", { name: "Reopen the loan" }));
  await user.click(await screen.findByRole("button", { name: "Close the loan" }));
  await screen.findByRole("button", { name: "Reopen the loan" });
  // It is out of the sidebar, and its address still opens it.
  expect(screen.queryByRole("link", { name: /^Lent to a friend/ })).toBeNull();
  await title("Lent to a friend");
});
