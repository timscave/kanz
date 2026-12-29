import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { REFUSALS } from "../../mock/syncing";
import { openApp } from "../../test/page";

const FIELD = "The file from the main server";
const OPENS = "My budget is on another computer";
const LEAVES = "Start a new budget instead";
const HOME = { level: 1, name: "Tuesday 15 December" } as const;
const button = (name: string) => screen.getByRole("button", { name });
const field = () => screen.getByLabelText<HTMLInputElement>(FIELD);
const said = (element: Element | null) => element?.textContent?.replaceAll("\u00a0", " ");
const focused = () => document.activeElement;

async function open({ browser = false } = {}) {
  const user = userEvent.setup();
  const app = await openApp("/", "new");
  if (browser) app.server.chooseFile = undefined;
  const { call } = app.server;
  const calls = vi.spyOn(app.server, "call");
  const asked = (which: string) => calls.mock.calls.filter(([name]) => name === which).length;
  return { ...app, user, call, calls, asked };
}

test("a computer without a budget connects by keyboard alone, and starts no budget", async () => {
  const { user, server, store, asked } = await open();
  expect(focused()).toBe(screen.getByLabelText("Name"));
  // Tab goes: the amount, Start budgeting, the other form.
  await user.tab();
  await user.tab();
  expect(focused()).toBe(button("Start budgeting"));
  await user.tab();
  expect(focused()).toBe(button(OPENS));
  await user.keyboard("{Enter}");
  await screen.findByRole("heading", { level: 1, name: "Connect to your budget" });
  expect(focused()).toBe(field());

  // Enter in an empty field asks nothing.
  await user.keyboard("{Enter}");
  expect(asked("connect_main")).toBe(0);

  await user.keyboard("/media/usb/notes.txt");
  for (const name of ["Choose the file", "Connect", LEAVES]) {
    await user.tab();
    expect(focused()).toBe(button(name));
  }
  for (const _ of ["Connect", "Choose the file", "the field"]) await user.tab({ shift: true });
  await user.keyboard("{Enter}");
  await screen.findByText(/This is not a file that/);
  expect(focused()).toBe(field());
  expect(field().getAttribute("aria-invalid")).toBe("true");

  await user.tab();
  await user.keyboard("{Enter}");
  await waitFor(() => expect(field().value).toBe("/media/usb/laptop.kanz"));
  expect(focused()).toBe(field());
  await user.keyboard("{Enter}");
  await screen.findByRole("heading", HOME);
  await screen.findByText("Connected. This computer has a copy of the budget now.");
  expect(server.follows.view.role).toBe("copy");
  expect(store.status().version).toBeGreaterThan(1);
  expect(asked("start_budget")).toBe(0);
});

test.each(Object.keys(REFUSALS) as (keyof typeof REFUSALS)[])(
  "a refusal is told as in Settings, and leaves the computer as it was: %s",
  async (name) => {
    const { user, server, store, asked } = await open();
    await user.click(button(OPENS));
    await user.type(field(), `/media/usb/${name}.kanz{Enter}`);
    const { message, next } = REFUSALS[name];
    await waitFor(() =>
      expect(said(document.getElementById(field().getAttribute("aria-describedby") ?? ""))).toBe(
        `${message} ${next}`.replaceAll("`", ""),
      ),
    );
    expect(field().value).toBe(`/media/usb/${name}.kanz`);
    expect(server.follows.view.role).toBe("main");
    expect(store.status().version).toBe(0);
    expect(asked("start_budget")).toBe(0);
  },
);

test("in a browser the path is typed", async () => {
  const { user } = await open({ browser: true });
  await user.click(button(OPENS));
  expect(screen.queryByRole("button", { name: "Choose the file" })).toBeNull();
  expect(
    screen.getByText("Type where the file is on this computer, with its whole path."),
  ).toBeTruthy();
});

test("going back keeps what was filled in, and the focus is where it was", async () => {
  const { user } = await open();
  await user.clear(screen.getByLabelText("Name"));
  await user.type(screen.getByLabelText("Name"), "Everyday account");
  await user.click(button(OPENS));
  await user.type(field(), "/media/usb/notes.txt{Enter}");
  await screen.findByText(/This is not a file that/);
  await user.click(button(LEAVES));
  expect(focused()).toBe(button(OPENS));
  expect(screen.getByLabelText<HTMLInputElement>("Name").value).toBe("Everyday account");
  // The refusal went with its form.
  await user.click(button(OPENS));
  expect(field().value).toBe("");
  expect(screen.queryByText(/This is not a file that/)).toBeNull();
});

test("no budget can be started from when it connects until the budget is here", async () => {
  const { user, server, call, calls } = await open();
  // Typed before, and no change that is lost with it.
  await user.type(screen.getByLabelText("What is in it today"), "2500");
  await user.click(button(OPENS));
  const { snapshot } = server;
  let answer = () => {};
  let bring = () => {};
  calls.mockImplementation(async (name, input) => {
    if (name === "connect_main") {
      await new Promise<void>((done) => {
        answer = done;
      });
    }
    return call(name, input);
  });
  vi.spyOn(server, "snapshot").mockImplementation(async () => {
    await new Promise<void>((done) => {
      bring = done;
    });
    return snapshot();
  });
  const isUnderWay = () => {
    expect(button("Connecting").getAttribute("aria-disabled")).toBe("true");
    expect(screen.getByText(/^Getting the budget from the main server/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: LEAVES })).toBeNull();
  };
  await user.type(field(), "/media/usb/laptop.kanz{Enter}");
  isUnderWay();
  await act(async () => answer());
  // It is connected, and its budget is still to be loaded.
  await screen.findByText("Connected. This computer has a copy of the budget now.");
  isUnderWay();
  await act(async () => bring());
  await screen.findByRole("heading", HOME);
  expect(screen.queryByText(/What you were changing/)).toBeNull();
});

test("no budget can be started while nobody knows how a connect ended", async () => {
  const { user, server, call, calls } = await open();
  await user.click(button(OPENS));
  let isBack = false;
  calls.mockImplementation(async (name, input) => {
    if (name === "connect_main") {
      // It is done, and its answer is lost.
      await call(name, input);
      return { problem: { code: "internal", message: "Something went wrong.", next: "" } };
    }
    if (name === "get_sync" && !isBack) {
      return { problem: { code: "internal", message: "Something went wrong.", next: "" } };
    }
    return call(name, input);
  });
  await user.type(field(), "/media/usb/laptop.kanz{Enter}");
  await screen.findByText(/^Something went wrong\./);
  expect(button("Connect").getAttribute("aria-disabled")).toBe("true");
  expect(screen.queryByRole("button", { name: LEAVES })).toBeNull();
  isBack = true;
  await screen.findByRole("heading", HOME, { timeout: 10_000 });
  expect(server.follows.view.role).toBe("copy");
});
