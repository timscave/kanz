import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router";
import { expect, test, vi } from "vitest";
import type { SyncView } from "../api/generated";
import { SYNCS } from "../mock/syncing";
import { LASTS } from "../store/Syncing";
import { openApp } from "../test/page";
import { SyncStatus } from "./SyncStatus";

const told = () => document.querySelector("[aria-live].unseen")?.textContent;
const status = (name: RegExp | string) => screen.getByRole("link", { name });

test("a main server has no line, unless another one took its place", async () => {
  const { server } = await openApp("/");
  await screen.findByRole("heading", { level: 1 });
  expect(document.querySelector(".sync-status")).toBeNull();
  act(() => server.follows.is({ ...SYNCS.alone, conflicts: 1 }));
  await screen.findAllByText("1 conflict");
  expect(document.querySelector(".sync-status")).toBeNull();
  act(() => server.follows.is(SYNCS["main-replaced"]));
  await screen.findByRole(
    "link",
    { name: /^Needs attention This computer is not the main/ },
    { timeout: LASTS * 2 },
  );
});

test("a screen reader hears what is news, and nothing of syncing or of each change", () => {
  const at = (sync: SyncView, conflicts = 0) => (
    <MemoryRouter>
      <SyncStatus sync={sync as never} conflicts={conflicts} />
    </MemoryRouter>
  );
  const { rerender } = render(at(SYNCS.connected));
  const after = (sync: SyncView, conflicts = 0) => {
    rerender(at(sync, conflicts));
    return told();
  };
  expect(told()).toBe("");
  expect(after(SYNCS.syncing)).toBe("");
  expect(after(SYNCS.connected)).toBe("");
  expect(after(SYNCS.offline)).toBe("Offline");
  expect(after(SYNCS["offline-queue"])).toBe("Offline");
  expect(after(SYNCS.syncing)).toBe("Offline");
  expect(after(SYNCS.connected)).toBe("Up to date");
  const revoked = "Needs attention. This computer has lost its access";
  expect(after(SYNCS.revoked)).toBe(revoked);
  expect(after(SYNCS.unable)).toBe("Needs attention. This computer cannot write the budget");
  expect(after(SYNCS.connected)).toBe("Up to date");
  expect(after(SYNCS.connected, 2)).toBe("2 conflicts");
});

test("a screen reader hears once that the budget file is lost", async () => {
  const { server } = await openApp("/");
  const after = async (sync: SyncView) => {
    act(() => server.follows.is(sync));
    await screen.findByRole("link", { name: sync.text }, { timeout: LASTS * 2 });
    return told();
  };
  expect(await after(SYNCS["offline-queue"])).toBe("Offline, 3 changes queued");
  const lost: SyncView = SYNCS["offline-lost"];
  expect(await after(lost)).toBe(lost.text);
  const another = { ...lost, text: lost.text.replace("3", "4"), queued: 4 };
  expect(await after(another)).toBe(lost.text);
  expect(await after(SYNCS.connected)).toBe("Up to date");
});

test("going offline changes one line, and keeps what was typed", async () => {
  const user = userEvent.setup();
  const { server } = await openApp("/spending");
  act(() => server.follows.is(SYNCS.connected));
  await screen.findByRole("link", { name: "Up to date" });
  await user.keyboard("n");
  const amount = screen.getByRole<HTMLInputElement>("textbox", { name: "Amount" });
  await user.type(amount, "45.00");
  const side = () => [...document.querySelectorAll(".sidebar a, .sidebar button")];
  const before = side();
  const page = document.querySelector("main")?.innerHTML;

  vi.useFakeTimers();
  act(() => server.follows.is(SYNCS["offline-queue"]));
  expect(status("Up to date")).toBeTruthy();
  act(() => void vi.advanceTimersByTime(LASTS));
  vi.useRealTimers();
  expect(status("Offline, 3 changes queued")).toBeTruthy();
  // The same elements in the same places, and nothing else on the screen is another one.
  expect(side()).toEqual(before);
  expect(document.querySelector("main")?.innerHTML).toBe(page);
  expect(document.activeElement).toBe(amount);
  expect(amount.value).toBe("45.00");
});

test("it opens Settings where the budget lives, also a second time", async () => {
  const user = userEvent.setup();
  const { server, router } = await openApp("/");
  act(() => server.follows.is(SYNCS.connected));
  for (let time = 0; time < 2; time += 1) {
    await user.click(await screen.findByRole("link", { name: "Up to date" }));
    await waitFor(() => expect(router.state.location.pathname).toBe("/settings"));
    const place = await screen.findByRole("region", { name: "Where the budget lives" });
    await waitFor(() => expect(document.activeElement).toBe(place));
    screen.getByRole("button", { name: "Disconnect" }).focus();
  }
});
