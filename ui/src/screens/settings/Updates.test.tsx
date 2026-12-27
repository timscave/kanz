import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test } from "vitest";
import { fakeShell, release } from "../../test/updates";
import { type UpdateState, UpdatesContext } from "../../updates/shell";
import { Updates } from "./Updates";

const found = release("0.5.0");
const CHECKED = "2026-12-27T12:00:00Z";

async function open(state: UpdateState, forcedOff = false) {
  const fake = fakeShell(state, forcedOff);
  await act(async () =>
    render(
      <UpdatesContext value={fake.shell}>
        <Updates />
      </UpdatesContext>,
    ),
  );
  return { ...fake, user: userEvent.setup() };
}
const says = () => screen.getByRole("status").textContent;
const button = (name: string) => screen.getByRole("button", { name });

test("there is nothing about updates outside of the desktop window", () => {
  render(<Updates />);
  expect(document.body.textContent).toBe("");
});

test("its one button does the next thing there is to do", async () => {
  const { shell, user, tell } = await open({ kind: "idle", checkedAt: null });
  expect(screen.getByText("Kanz 0.4.0")).toBeTruthy();
  expect(says()).toBe("Not checked yet.");
  await user.click(button("Look for updates"));
  expect(shell.check).toHaveBeenCalledOnce();
  tell({ kind: "checking" });
  expect(says()).toBe("Looking for a newer version…");
  tell({ kind: "idle", checkedAt: CHECKED });
  expect(says()).toMatch(/^Up to date\. Checked on 27 December at \d\d:\d\d\.$/);
  tell({ kind: "available", ...found });
  expect(says()).toBe("Kanz 0.5.0 is available.");
  await user.click(button("Download"));
  expect(shell.download).toHaveBeenCalledOnce();
  tell({ kind: "downloading", ...found, percent: 41.6, transferred: 1, total: 2 });
  expect(says()).toBe("Downloading Kanz 0.5.0: 41%.");
  tell({ kind: "ready", ...found });
  await user.click(button("Restart to update"));
  expect(shell.restart).toHaveBeenCalledOnce();
  tell({ kind: "error", ...found, stage: "install", message: "no room" });
  expect(says()).toBe("Kanz 0.5.0 could not be installed: no room.");
  await user.click(button("Try again"));
  expect(shell.retry).toHaveBeenCalledOnce();
});

test("a check that failed says why, until one is answered", async () => {
  const { shell, user, tell } = await open({ kind: "idle", checkedAt: CHECKED });
  shell.check.mockResolvedValue({ ok: false, message: "No network" });
  await user.click(button("Look for updates"));
  await waitFor(() => expect(says()).toBe("No network."));
  // What the window told of that check can come after its answer.
  tell({ kind: "checking" });
  tell({ kind: "idle", checkedAt: CHECKED });
  expect(says()).toBe("No network.");
  tell({ kind: "idle", checkedAt: "2026-12-27T16:00:00Z" });
  expect(says()).toMatch(/^Up to date/);
});

test("they are turned off and on", async () => {
  const { shell, user, tell } = await open({ kind: "idle", checkedAt: null });
  const toggle = screen.getByRole("switch");
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  await user.click(toggle);
  expect(shell.setEnabled).toHaveBeenCalledExactlyOnceWith(false);
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  tell({ kind: "disabled" });
  expect(says()).toBe("Updates are off.");
  expect(screen.queryByRole("button")).toBeNull();
});

test("the switch cannot change what the environment holds off", async () => {
  await open({ kind: "disabled" }, true);
  expect(screen.getByRole<HTMLButtonElement>("switch").disabled).toBe(true);
  expect(screen.getByText("KANZ_UPDATES=off holds it off")).toBeTruthy();
});

test("a Kanz that cannot update itself says why, and has no switch", async () => {
  await open({ kind: "unsupported", reason: "it runs from source" });
  expect(says()).toBe("This Kanz cannot update itself: it runs from source.");
  expect(screen.queryByRole("switch")).toBeNull();
});
