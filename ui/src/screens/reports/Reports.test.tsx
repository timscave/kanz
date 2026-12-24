import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router";
import { expect, test } from "vitest";
import { StoreContext } from "../../store/context";
import { Rules } from "../../store/rules";
import { Store } from "../../store/Store";
import { NO_BUDGET } from "../../test/large";
import { Network } from "../../test/Network";
import { mockModule, openApp } from "../../test/page";
import { Reports } from "./Reports";

const button = (name: string | RegExp) => screen.getByRole("button", { name });
const link = (name: string | RegExp) => screen.findByRole("link", { name });
const list = (name: string) => screen.findByRole("region", { name });
const figure = (text: string) => screen.findByText(text, { selector: ".figure > b" });
const isAt = (router: { readonly state: { readonly location: object } }, address: string) => {
  const { pathname, search } = router.state.location as Location;
  expect(`${pathname}${search}`).toBe(address);
};

test("a click goes down to a transaction, and the crumbs go up", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/reports");
  await figure("16 051.00");
  await user.click(await link(/^Everyday, /));
  isAt(router, "/reports?group=15");
  await user.click(await link(/^Eating out, .* in December/));
  isAt(router, "/reports?category=18");
  const level = within(await screen.findByRole("navigation", { name: "Level" }));
  expect(level.getByText("Eating out").getAttribute("aria-current")).toBe("page");
  const transactions = await screen.findByRole("list", { name: "Eating out in December" });
  const [first] = await within(transactions).findAllByRole("link");
  expect(first?.getAttribute("href")).toMatch(/^\/spending\?open=\d+$/);

  await user.click(level.getByRole("link", { name: "Everyday" }));
  isAt(router, "/reports?group=15");
  expect(document.activeElement).toBe(await link(/^Eating out, /));
  await user.click(await link("All spending"));
  isAt(router, "/reports");
  expect(document.activeElement).toBe(await link(/^Everyday, /));
});

test("a click on a column chooses the month, and Back chooses the one before", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/reports");
  await figure("16 051.00");
  expect(button(/^December, /).getAttribute("aria-pressed")).toBe("true");
  await user.click(button(/^November, /));
  isAt(router, "/reports?month=2026-11");
  expect(button(/^November, /).getAttribute("aria-pressed")).toBe("true");
  expect(await link(/^Everyday, .* in November, /)).toBeTruthy();
  expect(screen.getByText(/^Spent in November\./)).toBeTruthy();
  await router.navigate(-1);
  await figure("16 051.00");
});

test("the columns and the rows are walked with the arrows", async () => {
  const user = userEvent.setup();
  await openApp("/reports");
  await figure("16 051.00");
  button(/^December, /).focus();
  await user.keyboard("{ArrowLeft}");
  expect(document.activeElement).toBe(button(/^November, /));
  await user.keyboard("{Home}{ArrowLeft}");
  expect(document.activeElement).toBe(button(/^July, /));
  await user.keyboard("{Enter}");
  await waitFor(() => expect(button(/^July, /).getAttribute("aria-pressed")).toBe("true"));

  const rows = within(await list("Groups")).getAllByRole("link");
  rows[0]?.focus();
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(rows[1]);
  await user.keyboard("{Enter}");
  expect(
    await list(`Categories in ${rows[1]?.getAttribute("aria-label")?.split(",")[0]}`),
  ).toBeTruthy();
});

test("what the chart shows is a table for a screen reader", async () => {
  await openApp("/reports");
  const table = await screen.findByRole("table", { name: /^Spent in each month, / });
  const names = within(table).getAllByRole("columnheader");
  expect(names.map((one) => one.textContent)).toEqual([
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
  ]);
  expect(within(table).getByRole("row", { name: /^All spending .* 16.051\.00$/ })).toBeTruthy();
});

test("a group has its latest transactions and the way to all of them", async () => {
  await openApp("/reports?group=15");
  const categories = within(await list("Categories in Everyday"));
  await waitFor(() => {
    const found = categories
      .getAllByRole("link")
      .filter((one) => one.getAttribute("href")?.startsWith("/spending?open="));
    expect(found).toHaveLength(7);
  });
  const all = await link("All of Everyday in Spending");
  expect(all.getAttribute("href")).toBe("/spending?group=15&month=2026-12");
});

test("the second tab sets income against spending, and a month leads to its spending", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/reports");
  await user.click(await screen.findByRole("button", { name: "Income and spending" }));
  isAt(router, "/reports?show=income");
  expect(screen.getByRole("img", { name: /^Income and spending, / })).toBeTruthy();
  const months = within(await list("Months")).getAllByRole("link");
  expect(months).toHaveLength(6);
  expect(months[0]?.getAttribute("aria-label")).toMatch(/^December so far, income /);
  await user.click(await link(/^November, income /));
  isAt(router, "/reports?month=2026-11");
  expect(await screen.findByText(/^Spent in November\./)).toBeTruthy();
});

test("earlier months are reached with the period", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/reports");
  await user.click(await screen.findByRole("combobox", { name: "Months shown" }));
  const options = await screen.findAllByRole("option");
  expect(options.length).toBeGreaterThan(1);
  await user.click(options[1] as HTMLElement);
  isAt(router, "/reports?last=2026-06");
  expect(await screen.findByRole("button", { name: /^June, / })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /^December, / })).toBeNull();
});

test("an address of a group that is not there says so", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/reports?group=9999");
  await user.click(await screen.findByRole("button", { name: "Show all spending" }));
  isAt(router, "/reports");
  await figure("16 051.00");
});

test("a budget without categories says so, on both tabs", async () => {
  const newRules = async () => Rules.start(await mockModule());
  const network = new Network(await newRules(), NO_BUDGET);
  network.write("start_budget", {
    currency: "MAD",
    account: { name: "Current", kind: "current", balance: 1000 },
  });
  const store = new Store(await newRules(), network, network.bytes());
  const at = (address: string) =>
    render(
      <StoreContext value={store}>
        <MemoryRouter initialEntries={[address]}>
          <Reports />
        </MemoryRouter>
      </StoreContext>,
    );
  const { unmount } = at("/reports");
  expect(
    screen.getByText("There are no categories yet, so there is no spending to show."),
  ).toBeTruthy();
  unmount();
  at("/reports?show=income");
  expect(within(await list("Months")).getAllByRole("link").length).toBeGreaterThan(0);
  store.close();
});
