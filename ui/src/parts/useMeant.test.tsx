import { fireEvent, render, screen } from "@testing-library/react";
import { useLayoutEffect } from "react";
import { expect, test, vi } from "vitest";
import { useMeant } from "./useMeant";

function Keeps({ onKeep }: { readonly onKeep: () => void }) {
  const { begins, guard } = useMeant();
  useLayoutEffect(begins, [begins]);
  return (
    <button type="button" onClick={onKeep} {...guard}>
      Keep
    </button>
  );
}

function shown() {
  const onKeep = vi.fn();
  const came = performance.now();
  render(<Keeps onKeep={onKeep} />);
  const button = screen.getByRole("button", { name: "Keep" });
  /** A click that was made some time after the button came, whenever the page gets to it. */
  const clickedAfter = (time: number) => {
    const down = new MouseEvent("pointerdown", { bubbles: true });
    Object.defineProperty(down, "timeStamp", { value: came + time });
    fireEvent(button, down);
    fireEvent.click(button, { detail: 1 });
  };
  return { onKeep, clickedAfter };
}

test("a click counts from when it was made, and not from when a busy page gets to it", () => {
  const { onKeep, clickedAfter } = shown();
  const now = vi.spyOn(performance, "now").mockReturnValue(performance.now() + 2000);
  clickedAfter(200);
  expect(onKeep).not.toHaveBeenCalled();
  clickedAfter(1000);
  expect(onKeep).toHaveBeenCalledOnce();
  now.mockRestore();
});
