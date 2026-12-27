import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { fakeShell, release } from "../test/updates";
import { blocksOf } from "./ReleaseNotes";
import { type UpdateState, UpdatesContext } from "./shell";
import { UpdateButton } from "./UpdateButton";
import { LEAVE_MS, OPEN_MS } from "./UpdateNotes";
import { megabytes, NOTE_MS, progressOf, releasedOn, shownPercent } from "./updates";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const found = release("0.5.0");
const available: UpdateState = { kind: "available", ...found };
const ready: UpdateState = { kind: "ready", ...found };
const downloading = (transferred: number): UpdateState => ({
  kind: "downloading",
  ...found,
  percent: transferred / 910_000,
  transferred,
  total: 91_000_000,
});
const failed: UpdateState = {
  kind: "error",
  ...found,
  stage: "download",
  message: "The download failed: No network",
};

function open(state: UpdateState) {
  const fake = fakeShell(state);
  const drawn = render(
    <UpdatesContext value={fake.shell}>
      <UpdateButton />
    </UpdatesContext>,
  );
  return { ...fake, ...drawn };
}
const button = () => screen.getByRole("button");
const notes = () => screen.queryByRole("region");
const wait = (ms: number) => act(() => vi.advanceTimersByTime(ms));
const hover = () => {
  fireEvent.mouseEnter(button().parentElement as HTMLElement);
  wait(OPEN_MS);
};

test("there is no button without the desktop window", () => {
  render(<UpdateButton />);
  expect(screen.queryByRole("button")).toBeNull();
});

test("there is no button without an update", () => {
  const { tell } = open({ kind: "idle", checkedAt: null });
  for (const state of [
    { kind: "checking" },
    { kind: "disabled" },
    { kind: "unsupported", reason: "x" },
  ] as const) {
    tell(state);
    expect(screen.queryByRole("button")).toBeNull();
  }
});

test("one button downloads the update, shows how far it is, and restarts into it", async () => {
  const { shell, tell } = open({ kind: "idle", checkedAt: null });
  tell(available);
  const first = button();
  expect(first.getAttribute("aria-label")).toBe("Download Kanz 0.5.0");
  await act(async () => fireEvent.click(first));
  expect(shell.download).toHaveBeenCalledOnce();

  tell(downloading(37_900_000));
  expect(button()).toBe(first);
  expect(first.getAttribute("aria-label")).toBe("Downloading Kanz 0.5.0: 41%");
  expect(first.getAttribute("aria-disabled")).toBe("true");
  fireEvent.click(first);
  expect(shell.download).toHaveBeenCalledOnce();
  hover();
  expect(notes()?.textContent).toContain("0.5.0 · 37 of 91 MB");

  tell(ready);
  expect(first.getAttribute("aria-label")).toBe("Restart to update to Kanz 0.5.0");
  await act(async () => fireEvent.click(first));
  expect(shell.restart).toHaveBeenCalledOnce();
  tell({ kind: "installing", ...found });
  expect(first.getAttribute("aria-label")).toBe("Installing Kanz 0.5.0…");
});

test("a double click restarts once", async () => {
  const { shell } = open(ready);
  await act(async () => {
    fireEvent.click(button());
    fireEvent.click(button());
  });
  expect(shell.restart).toHaveBeenCalledOnce();
});

test("what is new opens over it, and closes when the pointer has gone or with Esc", () => {
  open(available);
  fireEvent.mouseEnter(button().parentElement as HTMLElement);
  expect(notes()).toBeNull();
  wait(OPEN_MS);
  expect(notes()?.getAttribute("aria-label")).toBe("What is new in 0.5.0");
  expect(notes()?.textContent).toContain("Update available. Click to download.");
  expect(notes()?.textContent).toContain("19 December");
  expect(notes()?.textContent).toContain("91 MB");
  expect(screen.getAllByRole("listitem").map((item) => item.textContent)).toEqual([
    "An update card. It is in the sidebar.",
    "kanz status says more.",
  ]);
  expect(screen.getByRole("link").getAttribute("href")).toBe(found.page);
  fireEvent.mouseLeave(button().parentElement as HTMLElement);
  wait(LEAVE_MS);
  expect(notes()).toBeNull();
  hover();
  fireEvent.keyDown(document, { key: "Escape" });
  expect(notes()).toBeNull();
});

test("a restart that is refused says why, for a while", async () => {
  const { shell } = open(ready);
  shell.restart.mockResolvedValue({ ok: false, message: "Update cancelled" });
  await act(async () => fireEvent.click(button()));
  expect(notes()?.textContent).toContain("Update cancelled");
  expect(screen.getByRole("status").textContent).toBe("Update cancelled");
  // Nobody asked for what is new.
  expect(screen.queryByRole("listitem")).toBeNull();
  wait(NOTE_MS);
  expect(notes()).toBeNull();
});

test("a failure says why by itself, and a press tries again", async () => {
  const { shell, tell } = open(downloading(0));
  tell(failed);
  expect(notes()?.textContent).toContain("The update did not download. Click to retry.");
  expect(notes()?.textContent).toContain("No network");
  wait(NOTE_MS);
  expect(notes()).toBeNull();
  const same = button();
  await act(async () => fireEvent.click(same));
  expect(shell.retry).toHaveBeenCalledOnce();
  tell({ kind: "checking" });
  expect(button()).toBe(same);
  expect(same.getAttribute("aria-label")).toBe("Looking for Kanz 0.5.0 again…");
});

test("a failed install links to where it can be got by hand", () => {
  open({ ...failed, stage: "install", releasePage: found.page } as UpdateState);
  hover();
  expect(screen.getByRole("link").textContent).toBe("Install it by hand from GitHub");
});

test("it listens no more once it is gone", () => {
  const { listeners, unmount } = open(available);
  expect(listeners.size).toBe(1);
  unmount();
  expect(listeners.size).toBe(0);
});

test("sizes, progress and dates are said in short", () => {
  expect(megabytes(91_400_000)).toBe("91 MB");
  expect(megabytes(9_140_000)).toBe("9.1 MB");
  expect(progressOf(downloading(90_999_999) as never)).toBe("90 of 91 MB");
  expect(progressOf({ ...downloading(5), total: 0, percent: 12.9 } as never)).toBe("12%");
  expect([Number.NaN, -1, 99.9, 120].map(shownPercent)).toEqual([0, 0, 99, 100]);
  const now = new Date("2027-01-03T12:00:00Z");
  expect(releasedOn("2026-12-19T12:00:00Z", now)).toBe("19 December 2026");
  expect(releasedOn("2027-01-02T12:00:00Z", now)).toBe("2 January");
  expect(releasedOn(null)).toBeNull();
  expect(releasedOn("soon")).toBeNull();
});

test("the notes of a release are read as headings, items and paragraphs", () => {
  expect(blocksOf("First\nline\n\n### Added\n- one\n  goes on\n* two\n\nLast")).toEqual([
    { kind: "text", text: "First line" },
    { kind: "title", text: "Added" },
    { kind: "item", text: "one goes on" },
    { kind: "item", text: "two" },
    { kind: "text", text: "Last" },
  ]);
  expect(blocksOf(" \n\n")).toEqual([]);
});

test("nothing in the notes becomes markup or a link", () => {
  const evil = "- <img src=x> [here](https://example.com) and **bold**";
  open({ kind: "available", ...release("0.5.0", { notes: evil }) });
  hover();
  expect(screen.getByRole("listitem").innerHTML).toBe("&lt;img src=x&gt; here and <b>bold</b>");
});
