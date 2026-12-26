import { readFileSync } from "node:fs";
import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import type { SyncView } from "../../api/generated";
import {
  choiceOf,
  NOTHING_HERE,
  ownChangesOf,
  REFUSALS,
  SYNCS,
  type SyncName,
  withoutBudget,
} from "../../mock/syncing";
import { openApp } from "../../test/page";
import { TO_READ } from "./Connect";

const FIELD = "The file from the main server";
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const field = () => screen.getByLabelText<HTMLInputElement>(FIELD);
const band = (name: string) => screen.getByRole("region", { name });
const said = (element: Element) => element.textContent?.replaceAll("\u00a0", " ");
/** Compared here: what does not have it would be printed with the whole page. */
const hasFocus = (element: Element) => {
  const { activeElement: is } = document;
  if (is !== element)
    throw new Error(`The focus is on ${is?.tagName} ${is?.textContent?.slice(0, 40)}`);
};
const QUESTION = "A budget is here already";
/** Until the question takes a click. */
const readIt = () => new Promise((done) => setTimeout(done, TO_READ));
const lives = () => screen.getByRole("region", { name: "Where the budget lives" });

interface Options {
  readonly sync?: SyncView;
  readonly at?: string;
  /** The budget is not on this computer. */
  readonly missing?: boolean;
  /** In a browser, which has no dialog that tells a path. */
  readonly browser?: boolean;
}

async function open({ sync = SYNCS.alone, at = "", missing, browser }: Options = {}) {
  const user = userEvent.setup();
  const app = await openApp("/");
  const { server } = app;
  if (browser) server.chooseFile = undefined;
  if (missing) {
    server.follows.isHere = false;
    const { call } = server;
    vi.spyOn(server, "call").mockImplementation(async (name, input) => {
      const reply = await call(name, input);
      if (name !== "get_status" || !reply.result) return reply;
      return { opened: reply.opened, result: { ...(reply.result as object), file_version: 0 } };
    });
  }
  act(() => server.follows.is(sync));
  await act(() => app.router.navigate(`/settings${at}`));
  await screen.findByRole("region", { name: "Where the budget lives" });
  await within(lives()).findByText(/Running, version/);
  const connects = async (file: string) => {
    await user.clear(field());
    await user.type(field(), `/media/usb/${file}{Enter}`);
  };
  return { ...app, user, connects };
}

const CRATES = `${import.meta.dirname}/../../../../crates`;
/** The table of `docs/plan.md`, by `text`: the sentences are written once, there. */
const PLAN = readFileSync(`${import.meta.dirname}/../../../../docs/plan.md`, "utf8")
  .split("`text` and `next` of `get_sync`")[1]
  ?.split("One of them is")[0]
  ?.split("\n")
  .filter((line) => /^\| [`]/.test(line))
  .map((line) => line.split("|").map((cell) => cell.trim()))
  .map(([, , text, next]) => ({
    text,
    next: next?.replace("`<folder>`", "<folder>") || undefined,
  }));

test("every state and reason in the plan is in the sample, with its words", () => {
  const { alone: _, ...states } = SYNCS;
  const words = Object.values(states).map(({ text, ...view }: SyncView) => ({
    text,
    next: view.next?.replace("/home/sample/.local/share/kanz", "<folder>"),
  }));
  expect(words).toEqual(PLAN);
});

const NEW_FILE = ["other-budget", "replaced", "revoked"];

test.each(Object.keys(SYNCS) as SyncName[])("Settings and the sidebar say %s", async (name) => {
  const sync: SyncView = SYNCS[name];
  await open({ sync });
  const words = said(lives()) ?? "";
  expect(words).toContain(sync.text);
  if (sync.next) expect(words).toContain(sync.next.replaceAll("`", ""));
  const line = document.querySelector(".sync-status");
  if (name === "alone") expect(line).toBeNull();
  else expect(line?.textContent).toContain(sync.text);
  expect(line?.textContent?.startsWith("Needs attention") ?? false).toBe(sync.reason !== undefined);

  const buttons = within(lives())
    .getAllByRole("button")
    .map((one) => one.textContent);
  if (sync.role === "main") expect(buttons).toEqual(["Connect to a main server"]);
  else
    expect(buttons).toEqual([NEW_FILE.includes(name) ? "Connect again" : "Sync now", "Disconnect"]);
});

test("what this computer has, when it synced and what is queued", async () => {
  const { server } = await open();
  expect(said(lives())).toContain("Has the budget. Running, version");
  expect(screen.getByText("One a day, the last 30 are kept")).toBeTruthy();
  expect(button("Open the folder")).toBeTruthy();

  act(() => server.follows.is(SYNCS.connected));
  expect(said(lives())).toContain("Has a copy of the budget. Running");
  expect(said(lives())).toContain("Up to date. Last synced today at 09:12");
  expect(screen.getByText("Made on the main server")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Open the folder" })).toBeNull();

  act(() => server.follows.is({ ...SYNCS.revoked, queued: 3 }));
  await within(lives()).findByText(/3 changes queued\. Make a new file/, {}, { timeout: 2000 });
  act(() => server.follows.is(SYNCS["main-replaced"]));
  expect(said(lives())).toContain("Has the budget as it was. Running");
});

test("offline says that what is changed is kept, and when it synced", async () => {
  await open({ sync: SYNCS["offline-queue"] });
  expect(said(lives())).toContain(
    "The main server does not answer. Go on as usual: what you change is kept here until it is back. Last synced today at 09:12.",
  );
});

test.each([
  ["that is shown", false, "Go on as usual: what you change is kept here until it is back."],
  ["that is not here", true, NOTHING_HERE],
])("offline says what became of the file of a budget %s", async (_, missing, first) => {
  const { next, ...sync } = SYNCS["offline-lost"];
  await open({ sync: { ...sync, next }, missing });
  expect(said(lives())).toContain(
    `The main server does not answer. ${first} ${next} Last synced today at 09:12.`,
  );
});

test("a copy without a budget never says that changes are kept here", async () => {
  const { server } = await open({ sync: { ...SYNCS.offline, synced: undefined }, missing: true });
  const words = () => said(document.body) ?? "";
  const never = /kept here|copy of the budget|Go on as usual|Last synced/;
  expect(said(lives())).toContain(`The main server does not answer. ${NOTHING_HERE}`);
  expect(words()).not.toMatch(never);
  for (const view of Object.values(SYNCS) as SyncView[]) {
    if (view.role !== "copy") continue;
    vi.useFakeTimers();
    act(() => server.follows.is(withoutBudget({ ...view, synced: undefined })));
    // With a queue the budget comes from another file, and the stream begins again after it.
    await act(() => vi.advanceTimersByTimeAsync(2000));
    vi.useRealTimers();
    expect(said(lives())).toContain(view.text);
    expect(words()).not.toMatch(never);
  }
});

test("Sync now asks the main server and tells a screen reader how it is", async () => {
  const { user, server } = await open({ sync: SYNCS.offline });
  server.follows.answer = (name) => {
    if (name !== "sync_now") return { result: SYNCS.offline };
    return { result: SYNCS.connected };
  };
  await user.click(button("Sync now"));
  // At once, and not after a second: the person waited for it.
  await waitFor(() => expect(button("Sync now").getAttribute("aria-disabled")).toBe("false"));
  expect(said(lives())).toContain("Up to date. Last synced");
  hasFocus(button("Sync now"));
  // Another state is told by the sidebar, so it is not said twice.
  const live = () => [...document.querySelectorAll("[aria-live]")].map((one) => one.textContent);
  expect(live().filter((words) => words === "Up to date")).toHaveLength(1);
  expect(lives().querySelector("[aria-live]")?.textContent).toBe("");

  // The same state again is no news for the sidebar, and somebody asked.
  await user.click(button("Sync now"));
  await waitFor(() => expect(lives().querySelector("[aria-live]")?.textContent).toBe("Up to date"));
  act(() => server.follows.is(SYNCS.alone));
  expect(lives().querySelector("[aria-live]")?.textContent).toBe("");
});

test("connecting works with the keyboard alone", async () => {
  const { user, server } = await open();
  button("Connect to a main server").focus();
  await user.keyboard("{Enter}");
  hasFocus(field());
  // Tab goes: Choose the file, Connect, Cancel, Close.
  await user.keyboard("/media/usb/notes.txt");
  const order = ["Choose the file", "Connect", "Cancel", "Close"];
  for (const name of order) {
    await user.tab();
    hasFocus(within(band("Connect to a main server")).getByRole("button", { name }));
  }
  for (const _ of order) await user.tab({ shift: true });
  hasFocus(field());

  // The refusal: the focus is in the field, and the line under it is what describes it.
  await user.keyboard("{Enter}");
  await screen.findByText(/This is not a file that/);
  hasFocus(field());
  expect(field().getAttribute("aria-invalid")).toBe("true");
  const line = document.getElementById(field().getAttribute("aria-describedby") ?? "");
  expect(said(line as Element)).toBe(
    "This is not a file that kanz devices add made. Choose the one it made on the main server.",
  );

  await user.tab();
  await user.keyboard("{Enter}");
  await waitFor(() => expect(field().value).toBe("/media/usb/laptop.kanz"));
  hasFocus(field());
  await user.keyboard("{Enter}");
  await screen.findByText("Connected. This computer has a copy of the budget now.");
  expect(server.follows.view.role).toBe("copy");
  await waitFor(() => expect(screen.queryByLabelText(FIELD)).toBeNull());
  // On the button that opened the form, which is another one by now.
  await waitFor(() => hasFocus(button("Sync now")));
});

test.each(Object.keys(REFUSALS) as (keyof typeof REFUSALS)[])(
  "a connect that is refused says what to do: %s",
  async (name) => {
    const { connects } = await open({ at: "?open=connect" });
    await connects(`${name}.kanz`);
    const { message, next } = REFUSALS[name];
    await waitFor(() =>
      expect(said(band("Connect to a main server"))).toContain(
        `${message} ${next}`.replaceAll("`", ""),
      ),
    );
    expect(field().value).toBe(`/media/usb/${name}.kanz`);
  },
);

test("in a browser the path is typed", async () => {
  const { user } = await open({ at: "?open=connect", browser: true });
  expect(screen.queryByRole("button", { name: "Choose the file" })).toBeNull();
  expect(
    screen.getByText("Type where the file is on this computer, with its whole path."),
  ).toBeTruthy();
  await user.type(field(), "/media/usb/laptop.kanz{Enter}");
  await screen.findByText("Connected. This computer has a copy of the budget now.");
});

test("a dialog that is closed leaves what was typed", async () => {
  const { user, server } = await open({ at: "?open=connect" });
  server.chooseFile = async () => undefined;
  await user.type(field(), "/media/usb/mine.kanz");
  await user.click(button("Choose the file"));
  expect(field().value).toBe("/media/usb/mine.kanz");
  await waitFor(() => hasFocus(field()));
});

test("the band can be closed while it connects, and the notice tells the end", async () => {
  const { user, server, connects } = await open({ at: "?open=connect" });
  const { call } = server;
  let go = () => {};
  vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    if (name === "connect_main") await new Promise<void>((done) => (go = done));
    return call(name, input);
  });
  await connects("laptop.kanz");
  await screen.findByText("Getting the budget from the main server. This can take a minute.");
  expect(button("Connecting").getAttribute("aria-disabled")).toBe("true");
  await user.click(button("Close"));
  expect(screen.queryByLabelText(FIELD)).toBeNull();
  // Opened again it still waits.
  await user.click(button("Connect to a main server"));
  expect(button("Connecting")).toBeTruthy();
  await user.click(button("Close"));
  await act(async () => go());
  await screen.findByText("Connected. This computer has a copy of the budget now.");
});

test("another budget is replaced only after its size, its age and where it is kept are read", async () => {
  const { user, server, connects } = await open({ at: "?open=connect" });
  await connects("other.kanz");
  const choice = await screen.findByRole("region", { name: QUESTION });
  expect(said(choice)).toContain("6 accounts and 668 changes, last changed today at 09:12.");
  expect(said(choice)).toContain(
    "What only this computer has is not in it. The budget that is here now is kept, in/home/sample",
  );
  expect(said(choice)).not.toMatch(/queue|conflict/);
  await readIt();
  // A second Enter replaces nothing.
  await waitFor(() => hasFocus(choice));
  await user.keyboard("{Enter}");
  expect(server.follows.view.role).toBe("main");
  for (const name of ["Keep this one", "Replace the budget here", "Close"]) {
    await user.tab();
    hasFocus(within(choice).getByRole("button", { name }));
  }
  await user.click(button("Keep this one"));
  expect(server.follows.view.role).toBe("main");

  await user.click(button("Connect to a main server"));
  await connects("other.kanz");
  await screen.findByRole("button", { name: "Replace the budget here" });
  await readIt();
  await user.click(button("Replace the budget here"));
  await screen.findByText(/^Connected\..* The one that was here is kept in .*\.db\.$/);
});

test("replacing a budget with a queue and conflicts says what becomes of both", async () => {
  const { connects } = await open({
    sync: { ...SYNCS["other-budget"], queued: 3, conflicts: 2 },
    at: "?open=connect",
  });
  await connects("other.kanz");
  const words = said(await screen.findByRole("region", { name: QUESTION }));
  expect(words).toContain(
    "3 changes are queued and 2 conflicts are not settled. If you replace the budget, they are never sent and leave the list. To have the 3 changes in this budget first, keep it and disconnect.",
  );
  expect(words).toContain(
    "The budget that is here now is kept without them. Kanz keeps the queue and the conflicts beside it and does not use them again.",
  );
});

test("a budget whose file is lost asks for what still waits, and promises nothing of the file", async () => {
  const { user, server, connects } = await open({
    sync: { ...SYNCS["other-budget"], queued: 1 },
    at: "?open=connect",
    missing: true,
  });
  await connects("other.kanz");
  const choice = await screen.findByRole("region", { name: "This computer had another budget" });
  const words = said(choice);
  expect(words).toContain(
    "This computer has another budget, and the file of it is missing or damaged.1 change is queued. If you replace the budget, it is never sent and leaves the list. To keep it, let this computer get its budget from its own main server again first: sync now.",
  );
  expect(words).toContain(
    "The list of what waits is kept, and Kanz does not use it again. It is in",
  );
  // There is no budget to keep or to have the change in, and nobody is sent to a terminal.
  expect(words).not.toMatch(
    /keep it and disconnect|budget that is here now|`|replace\b.*connect with/,
  );
  await readIt();
  await user.click(within(choice).getByRole("button", { name: "Keep what waits" }));
  expect(server.follows.view.queued).toBe(1);

  await user.click(button("Connect again"));
  await connects("other.kanz");
  await screen.findByRole("button", { name: "Replace the budget here" });
  await readIt();
  await user.click(button("Replace the budget here"));
  await screen.findByText(
    /^Connected\.[^.]*\. What waited for the one before is kept in .*\.queue\.db\.$/,
  );
});

test("what is asked is what the server counted, also when the page has not heard of it", async () => {
  const { server, connects } = await open({ sync: SYNCS["other-budget"], at: "?open=connect" });
  const { answer } = server.follows;
  vi.spyOn(server.follows, "answer").mockImplementation((name, input) =>
    name === "connect_main"
      ? { problem: choiceOf({ ...SYNCS["other-budget"], queued: 1 }) }
      : answer.call(server.follows, name, input),
  );
  await connects("other.kanz");
  const words = said(await screen.findByRole("region", { name: QUESTION }));
  expect(words).toContain("To have the change in this budget first, keep it and disconnect.");
  expect(words).toContain("The budget that is here now is kept without them.");
});

test("disconnecting says what it means, and what becomes of the queue", async () => {
  const { user, server } = await open({ sync: SYNCS.connected });
  await user.click(button("Disconnect"));
  const form = band("Disconnect");
  hasFocus(form);
  expect(said(form)).not.toContain("queued");
  // One is queued after the band was opened: it is told before it is done.
  act(() => server.follows.is({ ...SYNCS.connected, queued: 1 }));
  expect(said(form)).toContain(
    "1 change is still queued. When you disconnect, it is made in the budget here, and is not sent any more.",
  );
  await user.click(within(form).getByRole("button", { name: "Disconnect all the same" }));
  await screen.findByText("Disconnected from the main server. This computer goes on by itself.");
  expect(said(lives())).toContain("This computer is the main server");
});

test("a queue that the page has not heard of is not made in the budget without a word", async () => {
  const { user, server } = await open({ sync: SYNCS.connected });
  await user.click(button("Disconnect"));
  const asked = vi.spyOn(server.follows, "answer");
  asked.mockReturnValueOnce({
    problem: { code: "needs_choice", message: "2 changes are still queued.", next: "Look again." },
  });
  await user.click(within(band("Disconnect")).getByRole("button", { name: "Disconnect" }));
  expect(asked).toHaveBeenCalledWith("disconnect_main", { even_if_queued: false });
  await waitFor(() =>
    expect(said(band("Disconnect"))).toContain("2 changes are still queued. Look again."),
  );
});

test("disconnecting without a budget says why it is refused", async () => {
  const { user, server } = await open({ sync: withoutBudget(SYNCS.revoked), missing: true });
  await user.click(button("Disconnect"));
  await user.click(within(band("Disconnect")).getByRole("button", { name: "Disconnect" }));
  await waitFor(() =>
    expect(said(band("Disconnect"))).toContain(
      "The budget is not on this computer yet, so it cannot go on by itself. Disconnect once the budget is here.",
    ),
  );
  expect(server.follows.view.role).toBe("copy");
});

test("a double click on Connect does not answer the question", async () => {
  const { user, server } = await open({ at: "?open=connect" });
  const asked = vi.spyOn(server, "call");
  await user.type(field(), "/media/usb/other.kanz");
  await user.click(button("Connect"));
  await screen.findByRole("region", { name: QUESTION });
  // The second click of a double click, on each of the answers.
  for (const name of ["Replace the budget here", "Keep this one"]) await user.click(button(name));
  expect(screen.getByRole("region", { name: QUESTION })).toBeTruthy();
  const connects = asked.mock.calls.filter(([name]) => name === "connect_main");
  expect(connects.map(([, input]) => input.replace)).toEqual([false]);
  expect(server.follows.view.role).toBe("main");
});

test("the question goes with the form, however that goes, and is asked again", async () => {
  const { server, router, connects } = await open();
  await act(() => router.navigate("/settings?open=connect"));
  await connects("other.kanz");
  await screen.findByRole("region", { name: QUESTION });
  // Back, and not the button of the form.
  await act(() => router.navigate(-1));
  await waitFor(() => expect(screen.queryByRole("region", { name: QUESTION })).toBeNull());
  const asked = vi.spyOn(server, "call");
  await act(() => router.navigate("/settings?open=connect"));
  expect(field().value).toBe("");
  await connects("other.kanz");
  await screen.findByRole("region", { name: QUESTION });
  expect(asked.mock.calls.map(([name]) => name)).toContain("connect_main");
});

test("the sample asks in the words of the server", () => {
  const server = readFileSync(`${CRATES}/kanz-sync/src/join.rs`, "utf8");
  expect(server).toContain(`"${ownChangesOf(SYNCS.connected).message}"`);
  expect(server).toContain('"This computer has another budget: {accounts} and {changes}{when}."');
  expect(server).toContain('format!(", last changed {}", when.text)');
  // The test there has the whole sentences, broken over lines.
  const whole = server.replace(/\\\n\s*/g, "");
  const waits = (queued: number, conflicts = 0) => ({ ...SYNCS.connected, queued, conflicts });
  const asked = [choiceOf(waits(1), false), choiceOf(waits(3, 2)), ownChangesOf(waits(3, 2))];
  for (const { message, next } of asked) {
    const [here, ...others] = message.split(/(?<=\.) /);
    expect(whole).toContain(others.join(" "));
    if (here?.includes("missing")) expect(whole).toContain(`"${message}"`);
    expect(whole).toContain(`"${next}"`);
  }
  expect(whole).toContain('"To have the change in this budget first,"');
});

test.each([
  ["other.kanz", "This computer has another budget: 6 accounts and 668 changes"],
  ["changed.kanz", ownChangesOf(SYNCS.connected).message],
])("the question is true of another budget and of the same one: %s", async (file, sentence) => {
  const { connects } = await open({ at: "?open=connect" });
  await connects(file);
  const question = said(await screen.findByRole("region", { name: QUESTION })) ?? "";
  expect(question).toContain(sentence);
  expect(question).toContain("It is not the same as the one on the main server.");
  expect(question).toContain("What only this computer has is not in it.");
  expect(question).toContain("The budget that is here now is kept, in/home/sample");
  expect(question).not.toMatch(/[Dd]ifferent budget|Conflicts/);
});

test("what waits for the same budget stays in the list, and is said before", async () => {
  const waits = { ...SYNCS.replaced, queued: 2, conflicts: 1 };
  const { user, server, connects } = await open({ sync: waits, at: "?open=connect" });
  await connects("changed.kanz");
  const choice = await screen.findByRole("region", { name: QUESTION });
  const question = said(choice) ?? "";
  const [here, ...becomes] = ownChangesOf(waits).message.split(/(?<=\.) /);
  expect(question).toContain(here);
  expect(question).toContain(becomes.join(" "));
  expect(question).toContain("What only this computer has is not in it.");
  expect(question).not.toContain("does not use them again");
  await readIt();
  await user.click(within(choice).getByRole("button", { name: "Replace the budget here" }));
  await waitFor(() => expect(server.follows.view.conflicts).toBe(3));
  expect(server.follows.view.queued).toBe(0);
});

/** Holds the answer to one operation until the test lets it go. */
function hold(server: Awaited<ReturnType<typeof open>>["server"], which: string) {
  const call = vi.isMockFunction(server.call)
    ? (server.call.getMockImplementation() as typeof server.call)
    : server.call;
  let go = () => {};
  const spy = vi.spyOn(server, "call").mockImplementation(async (name, input) => {
    if (name === which) {
      await new Promise<void>((done) => {
        go = done;
      });
    }
    return call(name, input);
  });
  const times = () => spy.mock.calls.filter(([name]) => name === which).length;
  return { times, go: () => act(async () => go()) };
}

test("a disconnect that is refused after its form was closed is told by the notice", async () => {
  const { user, server } = await open({ sync: SYNCS.revoked, missing: true });
  const held = hold(server, "disconnect_main");
  await user.click(button("Disconnect"));
  await user.click(within(band("Disconnect")).getByRole("button", { name: "Disconnect" }));
  await user.click(button("Close"));
  await held.go();
  expect((await screen.findByRole("alert")).textContent).toContain(
    "The budget is not on this computer yet, so it cannot go on by itself.",
  );
});

test("a second press while it is under way asks nothing more", async () => {
  const { user, server } = await open({ sync: SYNCS.connected });
  const sync = hold(server, "sync_now");
  await user.click(button("Sync now"));
  await user.click(button("Syncing"));
  expect(sync.times()).toBe(1);
  await sync.go();
  await screen.findByRole("button", { name: "Sync now" });
  vi.mocked(server.call).mockRestore();

  const leave = hold(server, "disconnect_main");
  await user.click(button("Disconnect"));
  const press = () => within(band("Disconnect")).getByRole("button", { name: "Disconnect" });
  await user.click(press());
  await user.click(press());
  expect(leave.times()).toBe(1);
  await leave.go();
});

test("the focus stays in Settings when the form is closed while it connects", async () => {
  const { user, server, connects } = await open();
  await user.click(button("Connect to a main server"));
  const held = hold(server, "connect_main");
  await connects("laptop.kanz");
  await user.click(button("Close"));
  hasFocus(button("Connect to a main server"));
  await held.go();
  await waitFor(() => hasFocus(button("Sync now")));
});

test("nothing is promised before it is known whether the budget is here", async () => {
  const app = await openApp("/");
  const held = hold(app.server, "get_status");
  act(() => app.server.follows.is(SYNCS.offline));
  await act(() => app.router.navigate("/settings"));
  await screen.findByText(/The main server does not answer\./);
  expect(said(document.body)).not.toMatch(/kept here|No change can be made/);
  await held.go();
  await screen.findByText(/what you change is kept here/);
});

test("the lines of offline have their room in every state of a copy", async () => {
  const { server } = await open({ sync: SYNCS.connected });
  const room = () => lives().querySelector("[data-room]")?.getAttribute("data-room");
  const words = room();
  expect(words).toContain("The main server does not answer. Go on as usual");
  act(() => server.follows.is(SYNCS.offline));
  await screen.findByText(words ?? "", {}, { timeout: 2000 });
  expect(room()).toBe(words);
  act(() => server.follows.is(SYNCS.alone));
  expect(room()).toBeUndefined();
});

test("disconnecting promises no conflicts", async () => {
  await open({ sync: SYNCS.connected, at: "?open=disconnect" });
  const words = said(band("Disconnect"));
  expect(words).toContain("What is changed here from then on is not on the main server.");
  expect(words).toContain("Kanz then asks which budget stays here.");
  expect(words).not.toContain("Conflicts");
});
