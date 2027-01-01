import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter } from "react-router";
import { expect, test, vi } from "vitest";
import { App } from "../../App";
import type { Status } from "../../api/generated";
import { routes } from "../../routes";
import { openApp, openSample } from "../../test/page";

const button = (name: string | RegExp) => screen.getByRole("button", { name });
const field = (name: string) => screen.getByLabelText<HTMLInputElement>(name);
const line = (name: string) => {
  const found = screen.getAllByRole("listitem").find((one) => one.firstChild?.textContent === name);
  if (!found) throw new Error(`There is no line ${name}`);
  return found;
};

async function open(section = "") {
  const user = userEvent.setup();
  const app = await openApp(`/settings/${section}`);
  await screen.findByRole("heading", { level: 1, name: "Settings" });
  const setup = () => app.store.read("get_setup", {});
  const groups = () => {
    const answer = setup();
    return answer === "unknown" ? [] : (answer.ok?.groups ?? []);
  };
  return { ...app, user, setup, groups };
}

test("a format changes every figure at once", async () => {
  const { user } = await open();
  await user.click(field("Numbers"));
  await user.keyboard("1.234,56{Enter}");
  expect(screen.getByRole("link", { name: /Current account/ }).textContent).toContain("14.320,00");
  await user.click(field("Week starts on"));
  await user.keyboard("Sunday{Enter}");
  expect(field("Week starts on").value).toBe("Sunday");
});

test("the books are checked, everything can be taken out, and a refusal is told", async () => {
  const { user } = await open();
  await screen.findByText("Checked today at 09:00, everything adds up");
  // In its line, and in the notice each time, also when the line stays as it was.
  for (const _ of [1, 2]) {
    await user.click(button("Check the books"));
    expect(await screen.findAllByText("Checked today at 09:30, everything adds up")).toHaveLength(
      2,
    );
    await user.click(button("Dismiss"));
  }
  expect(screen.getByRole("link", { name: "JSON" }).getAttribute("href")).toBe(
    "/v1/admin/export?format=json",
  );
  expect(screen.getByText("One a day, the last 30 are kept")).toBeTruthy();
  await user.click(button("Open the folder"));
  await screen.findByText("The sample has no folder.");
});

test("the sections are chosen from the bar", async () => {
  const { user, router } = await open();
  // The narrow sidebar has a button of that name too, which the tests see without the styles.
  const bar = within(screen.getByRole("group", { name: "Settings" }));
  await user.click(bar.getByRole("button", { name: "Accounts" }));
  expect(router.state.location.pathname).toBe("/settings/accounts");
  await user.click(button("General"));
  expect(router.state.location.pathname).toBe("/settings");
});

test("a category is renamed, moved and hidden", async () => {
  const { user, groups } = await open("categories");
  const names = (group: string) =>
    groups()
      .find((one) => one.name === group)
      ?.categories.map((one) => one.name);
  await user.click(button(/^Fuel/));
  expect(document.activeElement).toBe(field("Name"));
  await user.clear(field("Name"));
  await user.type(field("Name"), "Petrol{Enter}");
  expect(names("Everyday")).toEqual(["Groceries", "Petrol", "Eating out", "Household"]);
  expect(screen.queryByRole("dialog")).toBeNull();
  await user.click(button(/^Petrol/));
  const modal = within(screen.getByRole("dialog", { name: "Petrol" }));
  await user.click(modal.getByRole("button", { name: "Move up" }));
  expect(names("Everyday")?.[0]).toBe("Petrol");
  // The notice is behind the modal, and Cancel would not take the move back.
  expect(modal.getByRole("status").textContent).toMatch(/Petrol/);
  expect(modal.getByRole("button", { name: "Done" })).toBeTruthy();
  expect(modal.getByRole<HTMLButtonElement>("button", { name: "Move up" }).disabled).toBe(true);
  await user.click(field("Group"));
  await user.keyboard("Bills{Enter}");
  expect(names("Bills")?.at(-1)).toBe("Petrol");
  await user.click(button("Hide"));
  expect(button(/^Petrol ?Hidden/)).toBeTruthy();
  expect(button("Show again")).toBeTruthy();
});

test("a name that is taken is told while it is typed", async () => {
  const { user } = await open("categories");
  await user.click(button(/^Fuel/));
  await user.clear(field("Name"));
  await user.type(field("Name"), "Groceries");
  expect(screen.getByRole("alert").textContent).toMatch(/Groceries already/);
  expect((button("Rename") as HTMLButtonElement).disabled).toBe(true);
});

test("what a deleted category holds goes to another", async () => {
  const { user, groups } = await open("categories");
  await user.click(button(/^Fuel/));
  await user.click(button("Delete"));
  const modal = within(screen.getByRole("dialog", { name: "Fuel" }));
  await modal.findByText(/Fuel has transactions or money/);
  expect(document.querySelector(".notice")).toBeNull();
  await user.click(field("Delete it, and put what it holds in"));
  await user.keyboard("Groceries{Enter}");
  await user.click(button("Delete"));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "Fuel" })).toBeNull());
  expect(groups().flatMap((one) => one.categories.map((other) => other.name))).not.toContain(
    "Fuel",
  );
});

test("a group and its categories are added, one after the other", async () => {
  const { user, groups } = await open("categories");
  await user.click(button("New group"));
  await user.type(field("Name"), "Garden{Enter}");
  expect(groups().at(-1)?.name).toBe("Garden");
  await user.click(button("Done"));
  await user.click(button("Add category to Garden"));
  await user.type(field("Name"), "Seeds{Enter}Tools{Enter}");
  expect(
    groups()
      .at(-1)
      ?.categories.map((one) => one.name),
  ).toEqual(["Seeds", "Tools"]);
  await user.click(button("Done"));
  await user.click(button("Garden"));
  await user.click(button("Colour 3"));
  expect(button("Colour 3").getAttribute("aria-pressed")).toBe("true");
});

test("a category is dragged to a place in another group, and a group to another place", async () => {
  const { groups } = await open("categories");
  const place = (name: string | RegExp) => button(name).closest(".setup-place") as HTMLElement;
  const drag = (from: HTMLElement, to: HTMLElement) => {
    fireEvent.dragStart(from, { dataTransfer: {} });
    fireEvent.dragOver(to);
    fireEvent.drop(to);
    fireEvent.dragEnd(from);
  };
  drag(place(/^Fuel/), place(/^Internet and phone/));
  expect(
    groups()[0]
      ?.categories.map((one) => one.name)
      .slice(1, 4),
  ).toEqual(["Electricity and water", "Fuel", "Internet and phone"]);
  drag(place("Everyday"), place("Bills"));
  expect(groups()[0]?.name).toBe("Everyday");
});

test("an account is renamed and put in another place, and one that holds money stays open", async () => {
  const { user } = await open("accounts");
  await user.click(button(/^Cash/));
  await user.clear(field("Name"));
  await user.type(field("Name"), "Wallet{Enter}");
  const accounts = screen.getByRole("navigation", { name: "Accounts" });
  const first = () => within(accounts).getAllByRole("link")[0]?.textContent;
  expect(first()).toMatch(/^Wallet/);
  await user.click(button(/^Wallet/));
  await user.click(button("Move down"));
  expect(first()).toMatch(/^Current account/);
  await user.click(button("Close the account"));
  await within(screen.getByRole("dialog")).findByText(/Wallet still holds/);
  expect(screen.queryByText(/^A closed account keeps its history/)).toBeNull();
});

test("what becomes of a closed account is said when it is closed", async () => {
  const { user, store } = await open("accounts");
  await store.run("manage_setup", { action: "add", what: "account", name: "Old", kind: "cash" });
  await user.click(await screen.findByRole("button", { name: /^Old/ }));
  // The last one goes no further down, and says so beside its buttons.
  expect(button("Move down").hasAttribute("disabled")).toBe(true);
  expect(screen.getByText("It is the last")).toBeTruthy();
  const closed = /^A closed account keeps its history/;
  expect(screen.queryByText(closed)).toBeNull();
  await user.click(button("Close the account"));
  await screen.findByText(closed);
  await user.click(button("Reopen the account"));
  await waitFor(() => expect(screen.queryByText(closed)).toBeNull());
});

test("the assistant is cut off and let in again", async () => {
  const { user } = await open("apps");
  await screen.findByText("Last used today at 09:12");
  await user.click(button("Revoke Assistant on this computer"));
  await screen.findByText("Revoked today at 09:30");
  await user.click(button("Connect Assistant on this computer"));
  await screen.findByText("Not used yet");
  expect(button("Revoke Assistant on this computer")).toBeTruthy();
});

test("a new app gets a token, shown once", async () => {
  const { user } = await open("apps");
  await user.click(await screen.findByRole("button", { name: "Connect an app" }));
  await user.type(field("Name"), "My script{Enter}");
  await screen.findByText("a-token-of-the-sample");
  const copy = vi.spyOn(navigator.clipboard, "writeText");
  await user.click(button("Copy"));
  expect(copy).toHaveBeenCalledWith("a-token-of-the-sample");
  await user.click(button("Done"));
  expect(screen.queryByText("a-token-of-the-sample")).toBeNull();
  expect(line("My script").textContent).toContain("Not used yet");
});

test("a new app that is refused says why in its form, and in the notice once that is closed", async () => {
  const { user, server } = await open("apps");
  const { call } = server;
  let go = () => {};
  vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    if (name !== "add_connection") return call(name, input);
    await new Promise<void>((done) => (go = done));
    return { problem: { code: "refused", message: "That name is taken." } };
  });
  const refused = async () => {
    await user.click(await screen.findByRole("button", { name: "Connect an app" }));
    await user.type(field("Name"), "My script{Enter}");
  };
  await refused();
  await act(async () => go());
  await within(screen.getByRole("dialog")).findByText("That name is taken.");
  expect(document.querySelector(".notice")).toBeNull();
  await user.click(button("Cancel"));
  await refused();
  await user.click(button("Cancel"));
  await act(async () => go());
  expect((await screen.findByRole("alert")).textContent).toContain("That name is taken.");
});

test("the limits are shown, and nothing there changes them", async () => {
  await open("apps");
  await screen.findByText("Limits for scripts");
  await screen.findByText(/The assistant on this computer has no limits/);
  expect(screen.queryByText("Limits for the assistant")).toBeNull();
  const limits = ["One change", "One bulk change", "One hour"].map(line);
  expect(limits.map((one) => one.lastChild?.textContent)).toEqual(["5\u202f000.00", "50", "120"]);
  for (const limit of limits) {
    expect(within(limit).queryAllByRole("button")).toEqual([]);
    expect(within(limit).queryAllByRole("textbox")).toEqual([]);
  }
});

/** Connected apps, with what the server says of the assistant's limits. */
async function withLimits(assistant_limits: Status["assistant_limits"] | undefined) {
  const { server, store } = await openSample();
  const { result } = await server.call("get_status", {});
  const status = { ...(result as Status), assistant_limits };
  vi.spyOn(server, "call").mockResolvedValue({ result: status });
  const router = createMemoryRouter(routes, { initialEntries: ["/settings/apps"] });
  render(<App router={router} store={store} />);
  await screen.findByText("Limits for scripts");
  return screen
    .getAllByRole("listitem")
    .filter((one) => one.firstChild?.textContent?.startsWith("One "))
    .map((one) => one.lastChild?.textContent);
}
const OF_SCRIPTS = ["5\u202f000.00", "50", "120"];

test("the limits the owner set for the assistant are shown", async () => {
  const shown = await withLimits({ amount: null, lines: 7, changes_an_hour: null });
  // The assistant's come first, and then those of scripts.
  expect(shown).toEqual(["No limit", "7", "No limit", ...OF_SCRIPTS]);
  expect(screen.getByText("Limits for the assistant")).toBeTruthy();
  expect(screen.queryByText(/has no limits/)).toBeNull();
});

test("a server that does not tell the assistant's limits still has the section", async () => {
  expect(await withLimits(undefined)).toEqual(OF_SCRIPTS);
  expect(screen.queryByText("Limits for the assistant")).toBeNull();
  expect(screen.queryByText(/has no limits/)).toBeNull();
});
