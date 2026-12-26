import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Notice } from "./Notice";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("a notice goes after a few seconds, but not while the pointer is on it", () => {
  const onDismiss = vi.fn();
  render(<Notice did="Assigned 500.00 to Groceries" onDismiss={onDismiss} />);
  const notice = screen.getByRole("status");
  act(() => vi.advanceTimersByTime(5000));
  fireEvent.pointerEnter(notice);
  act(() => vi.advanceTimersByTime(60_000));
  expect(onDismiss).not.toHaveBeenCalled();
  fireEvent.pointerLeave(notice);
  act(() => vi.advanceTimersByTime(6000));
  expect(onDismiss).toHaveBeenCalledOnce();
});

test("Undo and the cross do what they say", () => {
  const onUndo = vi.fn();
  const onDismiss = vi.fn();
  render(<Notice did="Assigned 500.00 to Groceries" onUndo={onUndo} onDismiss={onDismiss} />);
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  expect(onUndo).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
  expect(onDismiss).toHaveBeenCalledOnce();
});

test("a command of Kanz is drawn as one, and a backquote of a person stays", () => {
  const did = "Renamed Joe`s food to Ann`s food. Run `kanz check` on it.";
  const { container } = render(<Notice did={did} onDismiss={() => {}} />);
  expect(container.textContent).toBe("Renamed Joe`s food to Ann`s food. Run kanz check on it.");
  expect(container.querySelector("code")?.textContent).toBe("kanz check");
});
