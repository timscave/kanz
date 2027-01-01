import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { openApp } from "../../test/page";

/** A figure as the format writes it: with a narrow space for the thousands. */
const n = (text: string) => text.replaceAll(/(\d) (?=\d{3})/g, "$1\u202f");
const LAPTOP = n("New laptop, 2 400.00 saved, 9 200.00 by Nov 2027, 600.00 a month");
const list = () => screen.findByRole("region", { name: "Goals and loans" });
const rowOf = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name},`) });
const drawer = (name: string) => screen.getByRole("region", { name });
const modal = (name: string) => screen.getByRole("dialog", { name });
const button = (name: string) => screen.getByRole("button", { name });
const says = () => screen.getByRole("status").textContent;

async function choose(user: ReturnType<typeof userEvent.setup>, field: string, text: string) {
  const box = screen.getByRole("combobox", { name: field });
  await user.clear(box);
  await user.type(box, `${text}{Enter}`);
}

test("every goal and loan is a line that says what it has and what it needs", async () => {
  await openApp("/goals");
  await list();
  expect(rowOf("New laptop").getAttribute("aria-label")).toBe(`${LAPTOP}, 200.00 more needed`);
  expect(rowOf("Car insurance").getAttribute("aria-label")).toBe(
    n(
      "Car insurance, 2 450.00 saved, 4 200.00 a year, due Mar 2027, 525.00 a month, 175.00 more needed",
    ),
  );
  expect(rowOf("Car loan").getAttribute("aria-label")).toBe(
    n("Car loan, 48 500.00 owed, paid off by Feb 2030, 1 450.00 a month"),
  );
  expect(rowOf("Lent to a friend").getAttribute("aria-label")).toBe(
    n("Lent to a friend, 3 000.00 owed to you, A friend"),
  );
  expect(screen.getByRole("heading", { name: "Saving for" })).toBeTruthy();
  expect(screen.getByText("13 goals")).toBeTruthy();
  expect(screen.getByText("more needed this month").textContent).toBe(
    n("1 041.00 more needed this month"),
  );
});

// The calendar of a window of 640, of 716 or of 1280 with a goal open, of 960 and of 1280.
test.each([
  [140, ["175.00", "23.00", "200.00", "643.00"]],
  [216, ["175.00 more needed", "23.00 more needed", "200.00", "643.00"]],
  [436, ["175.00 more needed", "23.00 more needed", "200.00 more needed", "643.00 more needed"]],
  [572, ["175.00 more needed", "23.00 more needed", "200.00 more needed", "643.00 more needed"]],
])("what is needed stays in a calendar of %i px and leaves the share", async (width, said) => {
  const measure = vi
    .spyOn(Element.prototype, "getBoundingClientRect")
    .mockReturnValue(new DOMRect(0, 0, width, 30));
  try {
    await openApp("/goals");
    await list();
    const chips = [...document.querySelectorAll<HTMLElement>(".goal-line .chip")];
    expect(chips.map((chip) => chip.textContent)).toEqual(said);
    for (const chip of chips) {
      const words = chip.parentElement as HTMLElement;
      const bar = words.previousElementSibling as HTMLElement;
      const dot = (width * Number.parseFloat(bar.style.width)) / 100;
      const share = Number.parseFloat((bar.firstElementChild as HTMLElement).style.width) / 100;
      // A letter of the words is 6.4 px wide at most, and the ground of the chip 12 px more.
      const length = (chip.textContent ?? "").length * 6.4 + 12;
      if (words.classList.contains("before")) {
        expect(dot - 14 - length).toBeGreaterThanOrEqual(dot * share);
      } else {
        expect(dot + 15 + length).toBeLessThanOrEqual(width);
      }
    }
    // Who cannot see the line is told all of it.
    expect(rowOf("Family loan").getAttribute("aria-label")).toContain("643.00 more needed");
  } finally {
    measure.mockRestore();
  }
});

test("the arrows walk the goals, Enter opens one, and Esc gives the focus back", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/goals");
  await list();
  rowOf("Car insurance").focus();
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(rowOf("Domains"));
  await user.keyboard("{Enter}");
  expect(router.state.location.search).toBe("?open=38");
  expect(rowOf("Domains").getAttribute("aria-current")).toBe("true");
  expect(drawer("Domains").contains(document.activeElement)).toBe(true);
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("region", { name: "Domains" })).toBeNull();
  expect(document.activeElement).toBe(rowOf("Domains"));
});

test("with a goal open, the arrows walk the goals and the drawer follows", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/goals");
  await list();
  await user.click(rowOf("Car insurance"));
  expect(drawer("Car insurance").contains(document.activeElement)).toBe(true);
  rowOf("Car insurance").focus();
  await user.keyboard("{ArrowDown}{ArrowDown}");
  expect(drawer("Eid gifts")).toBeTruthy();
  expect(rowOf("Eid gifts").getAttribute("aria-current")).toBe("true");
  // The focus stays in the calendar until Enter.
  expect(document.activeElement).toBe(rowOf("Eid gifts"));
  await user.keyboard("{Enter}");
  expect(drawer("Eid gifts").contains(document.activeElement)).toBe(true);

  // A loan opens on its own screen, so the last goal stays.
  rowOf("New phone").focus();
  await user.keyboard("{ArrowUp}{ArrowDown}{ArrowDown}");
  expect(document.activeElement).toBe(rowOf("Car loan"));
  expect(drawer("New phone")).toBeTruthy();
  await user.keyboard("{Escape}");
  expect(document.querySelector(".drawer")).toBeNull();
  expect(router.state.location.search).toBe("");
});

test("Back does not go through every goal that the arrows went past", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/goals");
  await list();
  await user.click(rowOf("Car insurance"));
  rowOf("Car insurance").focus();
  await user.keyboard("{ArrowDown}{ArrowDown}{ArrowDown}");
  expect(drawer("Car tax")).toBeTruthy();
  await act(() => router.navigate(-1));
  expect(router.state.location.search).toBe("");
  expect(document.querySelector(".drawer")).toBeNull();
});

test("the arrows leave the form of a goal as it is", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/goals?open=74&change=yes");
  await list();
  await user.type(screen.getByRole("textbox", { name: "Goal" }), "{Control>}a{/Control}9000");
  rowOf("New laptop").focus();
  await user.keyboard("{ArrowDown}");
  expect(router.state.location.search).toBe("?open=74&change=yes");
  expect(screen.getByRole<HTMLInputElement>("textbox", { name: "Goal" }).value).toBe("9000");
});

test("a loan opens on its own screen", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/goals");
  await list();
  await user.click(rowOf("Family loan"));
  await waitFor(() => expect(router.state.location.pathname).toBe("/accounts/370"));
});

test("a goal is funded for this month, and that is undone", async () => {
  const user = userEvent.setup();
  await openApp("/goals?open=74");
  await list();
  const open = within(drawer("New laptop"));
  // What it needs a month is a fact, and how it gets there is told while this month needs more.
  expect(open.getByText("A month").textContent).toBe("A month 600.00");
  expect(open.getByText(/ gets you there by /)).toBeTruthy();
  expect(open.getByText("since Jul 2026")).toBeTruthy();
  expect(open.getAllByRole("listitem").map((line) => line.textContent)).toEqual([
    "December400.00",
    "November400.00",
    "October400.00",
    "September400.00",
  ]);
  await user.click(button("Fund this month 200.00"));
  expect(open.queryByText(/ gets you there by /)).toBeNull();
  expect(open.getAllByRole("listitem")[0]?.textContent).toBe("December600.00");
  // Its button is gone, and the focus is still in the drawer.
  expect(document.activeElement).toBe(button("Change the goal"));
  await user.keyboard("{Control>}z{/Control}");
  await waitFor(() => expect(button("Fund this month 200.00")).toBeTruthy());
  expect(open.getByText(/ gets you there by /)).toBeTruthy();
});

test("an overspent goal is covered in its drawer", async () => {
  const user = userEvent.setup();
  const { store } = await openApp("/goals?open=74");
  await list();
  await act(() =>
    store.run("add_transaction", {
      amount: 3000,
      title: "Café du coin",
      category: "New laptop",
      account: "Current account",
    }),
  );
  await user.click(button("Cover"));
  const cover = await screen.findByRole("dialog", { name: "Cover New laptop" });
  await user.type(within(cover).getByRole("combobox", { name: "From" }), "Emergency{Enter}");
  await user.click(within(cover).getByRole("button", { name: "Cover" }));
  await waitFor(() => expect(screen.queryByRole("button", { name: "Cover" })).toBeNull());
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(drawer("New laptop").contains(document.activeElement)).toBe(true);
});

test("changing a goal shows the new monthly amount before it is saved", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/goals?open=74");
  await list();
  await user.click(button("Change the goal"));
  expect(router.state.location.search).toBe("?open=74&change=yes");
  expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Goal" }));
  expect(button("Save changes").hasAttribute("disabled")).toBe(true);
  await choose(user, "Due", "feb 2028");
  expect(says()).toBe("480.00 a month instead of 600.00.");
  expect(rowOf("New laptop").getAttribute("aria-label")).toContain("600.00 a month");

  await user.click(button("Save changes"));
  expect(document.activeElement).toBe(button("Change the goal"));
  expect(rowOf("New laptop").getAttribute("aria-label")).toBe(
    n("New laptop, 2 400.00 saved, 9 200.00 by Feb 2028, 480.00 a month, 80.00 more needed"),
  );
  await user.keyboard("{Control>}z{/Control}");
  await waitFor(() =>
    expect(rowOf("New laptop").getAttribute("aria-label")).toBe(`${LAPTOP}, 200.00 more needed`),
  );
});

test("an amount that is no amount is told and not saved, and Esc closes the form first", async () => {
  const user = userEvent.setup();
  const { store } = await openApp("/goals?open=74&change=yes");
  await list();
  const { version } = store.status();
  const field = screen.getByRole("textbox", { name: "Goal" });
  await user.clear(field);
  await user.type(field, "a lot{Enter}");
  expect(says()).toMatch(/amount/);
  expect(store.status().version).toBe(version);
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("textbox", { name: "Goal" })).toBeNull();
  expect(document.activeElement).toBe(button("Change the goal"));
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("region", { name: "New laptop" })).toBeNull();
});

test("a goal is paused and goes on", async () => {
  const user = userEvent.setup();
  await openApp("/goals?open=72");
  await list();
  await user.click(button("Pause"));
  expect(rowOf("Vacation").getAttribute("aria-label")).toBe(
    n("Vacation, 6 200.00 saved, 12 000.00 by Aug 2027, paused"),
  );
  expect(screen.getByText("It is paused, and asks for nothing until you resume it.")).toBeTruthy();
  await user.click(button("Resume"));
  expect(rowOf("Vacation").getAttribute("aria-label")).toContain("756.00 a month");
});

test("a goal that is reached can be removed, and its money stays", async () => {
  const user = userEvent.setup();
  const { store } = await openApp("/goals?open=74");
  await list();
  expect(screen.queryByRole("button", { name: "Remove the goal" })).toBeNull();
  await user.click(button("Change the goal"));
  const field = screen.getByRole("textbox", { name: "Goal" });
  await user.clear(field);
  await user.type(field, "2000");
  expect(says()).toBe("All of it is there already.");
  await user.keyboard("{Enter}");
  expect(rowOf("New laptop").getAttribute("aria-label")).toContain("reached");
  // Under the other buttons, with a line between.
  expect(button("Remove the goal").parentElement?.className).toBe("actions apart-from");
  expect(button("Remove the goal").parentElement?.childElementCount).toBe(1);
  await user.click(button("Remove the goal"));
  expect(screen.queryByRole("button", { name: /^New laptop,/ })).toBeNull();
  expect(store.notice()?.text).toBe("Removed the New laptop goal");
  await user.keyboard("{Control>}z{/Control}");
  await waitFor(() => expect(rowOf("New laptop")).toBeTruthy());
});

test("a new goal makes its category in a group", async () => {
  const user = userEvent.setup();
  const { store } = await openApp("/goals");
  await list();
  await user.click(button("New goal"));
  const name = screen.getByRole("combobox", { name: "Name" });
  expect(document.activeElement).toBe(name);
  await user.type(name, "Summer camp");
  // A click elsewhere keeps the name that was typed.
  await user.click(screen.getByRole("textbox", { name: "Amount" }));
  expect((name as HTMLInputElement).value).toBe("Summer camp");
  await user.keyboard("3000");
  await choose(user, "Group", "Kids");
  expect(button("Create the goal").hasAttribute("disabled")).toBe(true);
  expect(button("Create the goal").nextElementSibling?.textContent).toBe("It needs a month.");
  await choose(user, "Due", "jun 2027");
  expect(says()).toBe("429.00 a month from now to Jun 2027.");
  await user.click(button("Create the goal"));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(button("New goal"));
  expect(rowOf("Summer camp").getAttribute("aria-label")).toBe(
    n("Summer camp, 0.00 saved, 3 000.00 by Jun 2027, 429.00 a month, 429.00 more needed"),
  );
  await waitFor(() => expect(store.waiting()).toBe(0));
  await user.keyboard("{Control>}z{/Control}");
  await waitFor(() => expect(screen.queryByRole("button", { name: /^Summer camp,/ })).toBeNull());
});

test("a new goal that the server refuses says why in its form, which stays", async () => {
  const user = userEvent.setup();
  const { store } = await openApp("/goals?open=new");
  await list();
  await user.type(screen.getByRole("combobox", { name: "Name" }), "Summer camp{Enter}");
  await user.type(screen.getByRole("textbox", { name: "Amount" }), "3000");
  await choose(user, "Due", "jun 2027");
  const refusal = { code: "stale", message: "It changed meanwhile." } as const;
  const run = vi
    .spyOn(store, "run")
    .mockReturnValue(
      Object.assign(Promise.resolve({ problem: refusal }), { predicted: undefined }) as never,
    );
  await user.click(button("Create the goal"));
  await waitFor(() => expect(says()).toBe("It changed meanwhile."));
  expect(modal("New goal")).toBeTruthy();
  const options = run.mock.calls[0]?.[2];
  expect(typeof options?.quiet === "function" && options.quiet(refusal as never)).toBe(true);
  // What is typed next is another goal.
  await user.type(screen.getByRole("textbox", { name: "Amount" }), "0");
  expect(says()).not.toBe("It changed meanwhile.");
});

test("a category that is there gets a goal, every year", async () => {
  const user = userEvent.setup();
  await openApp("/goals?open=new");
  await list();
  await choose(user, "Name", "Clothing");
  expect(screen.getByRole("combobox", { name: "Group" }).hasAttribute("disabled")).toBe(true);
  // All that is explained is that its target goes.
  expect([...modal("New goal").querySelectorAll(".hint")].map((one) => one.textContent)).toEqual([
    n("Its target, 450.00 every month, is replaced."),
  ]);
  await user.type(screen.getByRole("textbox", { name: "Amount" }), "1200");
  await choose(user, "Due", "dec 2027");
  await choose(user, "How often", "Every");
  await user.click(button("Create the goal"));
  expect(rowOf("Clothing").getAttribute("aria-label")).toContain(
    n("1 200.00 a year, due Dec 2027"),
  );
});

test("what needs more is shown alone and funded together, the soonest first", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/goals");
  await list();
  await user.click(button("More needed 4"));
  expect(router.state.location.search).toBe("?show=needed");
  const lines = within(await list()).getAllByRole("button");
  expect(lines.map((line) => line.getAttribute("aria-label")?.split(",")[0])).toEqual([
    "Car insurance",
    "Domains",
    "New laptop",
    "Family loan",
  ]);
  await user.click(button(n("Fund targets 1 041.00")));
  expect(screen.getByText("Nothing needs more this month.")).toBeTruthy();
  expect(button("Fund targets").hasAttribute("disabled")).toBe(true);
  await user.click(button("Show all goals"));
  expect(rowOf("Family loan").getAttribute("aria-label")).not.toContain("needed");
  await user.keyboard("{Control>}z{/Control}");
  await waitFor(() => expect(rowOf("Family loan").getAttribute("aria-label")).toContain("643.00"));
});

test("with nothing ready to assign, a goal says so and is not funded", async () => {
  const { store } = await openApp("/goals?open=74");
  await list();
  await store.run("assign", { category: "Groceries", add: 1250 });
  const fund = button("Fund this month 200.00");
  await waitFor(() => expect(fund.hasAttribute("disabled")).toBe(true));
  expect(fund.nextElementSibling?.textContent).toBe("There is nothing ready to assign.");
});

test("a new budget has no goals, and is asked for a group first", async () => {
  const user = userEvent.setup();
  const { router } = await openApp("/goals", "started");
  expect(await screen.findByText("There are no goals yet.")).toBeTruthy();
  await user.click(screen.getAllByRole("button", { name: "New goal" })[0] as HTMLElement);
  expect(modal("New goal").textContent).toContain(
    "A goal is in a group, and there are no groups yet.",
  );
  await user.click(button("Add a group"));
  await waitFor(() => expect(router.state.location.pathname).toMatch(/^\/settings/));
});

test("an address of a goal that is not there opens nothing", async () => {
  await openApp("/goals?open=99999");
  await list();
  expect(document.querySelector(".drawer, .modal")).toBeNull();
});
