import { readFileSync } from "node:fs";
import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import type { SyncView } from "../../api/generated";
import { NOTHING_HERE, REFUSALS, SYNCS, type SyncName, withoutBudget } from "../../mock/syncing";
import { openApp } from "../../test/page";

const FIELD = "The file from the main server";
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const field = () => screen.getByLabelText<HTMLInputElement>(FIELD);
const band = (name: string) => screen.getByRole("region", { name });
const said = (element: Element) => element.textContent?.replaceAll("\u00a0", " ");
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

/** The table of `docs/plan.md`, by `text`: the sentences are written once, there. */
const PLAN = readFileSync(`${import.meta.dirname}/../../../../docs/plan.md`, "utf8")
  .split("`text` and `next` of `get_sync`")[1]
  ?.split("One of them is")[0]
  ?.split("\n")
  .filter((line) => /^\| [`]/.test(line))
  .map((line) => line.split("|").map((cell) => cell.trim()))
  .map(([, , text, next]) => ({ text, next: next || undefined }));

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
    act(() => void vi.advanceTimersByTime(2000));
    vi.useRealTimers();
    expect(said(lives())).toContain(view.text);
    expect(words()).not.toMatch(never);
  }
});

test("Sync now asks the main server and tells a screen reader how it is", async () => {
  const { user, server } = await open({ sync: SYNCS.offline });
  server.follows.answer = (name) => {
    expect(name).toBe("sync_now");
    return { result: SYNCS.connected };
  };
  await user.click(button("Sync now"));
  await waitFor(() => expect(lives().querySelector("[aria-live]")?.textContent).toBe("Up to date"));
  // At once: the person waited for it.
  expect(said(lives())).toContain("Up to date. Last synced");
  expect(document.activeElement).toBe(button("Sync now"));
  // It goes with the state it was about.
  act(() => server.follows.is(SYNCS.alone));
  expect(lives().querySelector("[aria-live]")?.textContent).toBe("");
});

test("connecting works with the keyboard alone", async () => {
  const { user, server } = await open();
  button("Connect to a main server").focus();
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(field());
  // Tab goes: Choose the file, Connect, Cancel, Close.
  await user.keyboard("/media/usb/notes.txt");
  const order = ["Choose the file", "Connect", "Cancel", "Close"];
  for (const name of order) {
    await user.tab();
    expect(document.activeElement).toBe(
      within(band("Connect to a main server")).getByRole("button", { name }),
    );
  }
  for (const _ of order) await user.tab({ shift: true });
  expect(document.activeElement).toBe(field());

  // The refusal: the focus is in the field, and the line under it is what describes it.
  await user.keyboard("{Enter}");
  await screen.findByText(/This is not a file that/);
  expect(document.activeElement).toBe(field());
  expect(field().getAttribute("aria-invalid")).toBe("true");
  const line = document.getElementById(field().getAttribute("aria-describedby") ?? "");
  expect(said(line as Element)).toBe(
    "This is not a file that kanz devices add made. Choose the one it made on the main server.",
  );

  await user.tab();
  await user.keyboard("{Enter}");
  await waitFor(() => expect(field().value).toBe("/media/usb/laptop.kanz"));
  expect(document.activeElement).toBe(field());
  await user.keyboard("{Enter}");
  await screen.findByText("Connected. This computer has a copy of the budget now.");
  expect(server.follows.view.role).toBe("copy");
  expect(screen.queryByLabelText(FIELD)).toBeNull();
  await waitFor(() => expect(document.activeElement).toBe(lives()));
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
  await waitFor(() => expect(document.activeElement).toBe(field()));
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
  const choice = await screen.findByRole("region", { name: "Two different budgets" });
  expect(said(choice)).toContain("6 accounts and 668 changes, last changed today at 09:12.");
  expect(said(choice)).toContain("The one that is here now is kept, in/home/sample");
  expect(said(choice)).not.toMatch(/queue|conflict/);
  // A second Enter replaces nothing.
  await waitFor(() => expect(document.activeElement).toBe(choice));
  await user.keyboard("{Enter}");
  expect(server.follows.view.role).toBe("main");
  for (const name of ["Replace the budget here", "Keep this one", "Close"]) {
    await user.tab();
    expect(document.activeElement).toBe(within(choice).getByRole("button", { name }));
  }
  await user.click(button("Keep this one"));
  expect(server.follows.view.role).toBe("main");

  await user.click(button("Connect to a main server"));
  await connects("other.kanz");
  await user.click(await screen.findByRole("button", { name: "Replace the budget here" }));
  await screen.findByText(/^Connected\..* The one that was here is kept in .*\.db\.$/);
});

test("replacing a budget with a queue and conflicts says what becomes of both", async () => {
  const { connects } = await open({
    sync: { ...SYNCS["other-budget"], queued: 3, conflicts: 2 },
    at: "?open=connect",
  });
  await connects("other.kanz");
  const words = said(await screen.findByRole("region", { name: "Two different budgets" }));
  expect(words).toContain(
    "3 changes are queued and 2 conflicts are not settled. If you replace the budget, they are never sent and leave the list. To have the 3 changes in this budget first, keep it and disconnect.",
  );
  expect(words).toContain(
    "The budget that is here now is kept without them. Kanz keeps the queue and the conflicts beside it and does not use them again.",
  );
});

test("disconnecting says what it means, and what becomes of the queue", async () => {
  const { user, server } = await open({ sync: SYNCS.connected });
  await user.click(button("Disconnect"));
  const form = band("Disconnect");
  expect(document.activeElement).toBe(form);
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
