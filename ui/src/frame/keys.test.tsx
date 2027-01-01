import { fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { expect, test, vi } from "vitest";
import { KEYS, type KeyAnswers, LevelContext, useKeys, useLevel } from "./keys";

function Answers({ to }: { to: KeyAnswers }) {
  useKeys(to);
  return null;
}
const press = (key: string, more: object = {}, target: Element = document.body) =>
  // `fireEvent` says whether the browser may still do what the key means to it.
  fireEvent.keyDown(target, { key, ...more });

test("no key is given twice", () => {
  expect(new Set(KEYS.map(({ keys }) => keys)).size).toBe(KEYS.length);
});

test("a key, a mix and one of two keys", () => {
  const to = { search: vi.fn(), redo: vi.fn(), undo: vi.fn(), goGoals: vi.fn(), goBudget: vi.fn() };
  render(<Answers to={to} />);
  expect(press("k", { ctrlKey: true })).toBe(false);
  expect(to.search).toHaveBeenCalledOnce();
  press("Z", { ctrlKey: true, shiftKey: true });
  expect(to.redo).toHaveBeenCalledOnce();
  expect(to.undo).not.toHaveBeenCalled();
  press("g");
  press("g");
  expect(to.goGoals).toHaveBeenCalledOnce();
  press("b");
  expect(to.goBudget).not.toHaveBeenCalled();
  press("g");
  press("b");
  expect(to.goBudget).toHaveBeenCalledOnce();
});

test("the second of two keys is not waited for long, and may be a key of its own", () => {
  const to = { goBudget: vi.fn(), addTransaction: vi.fn() };
  render(<Answers to={to} />);
  const now = vi.spyOn(Event.prototype, "timeStamp", "get");
  now.mockReturnValue(1000);
  press("g");
  now.mockReturnValue(4000);
  press("b");
  expect(to.goBudget).not.toHaveBeenCalled();
  press("g");
  press("n");
  expect(to.addTransaction).toHaveBeenCalledOnce();
  now.mockRestore();
});

test("while typing in a field only Esc, Enter and Ctrl answer", () => {
  const to = {
    addTransaction: vi.fn(),
    up: vi.fn(),
    close: vi.fn(),
    open: vi.fn(),
    search: vi.fn(),
  };
  render(
    <>
      <Answers to={to} />
      <input aria-label="Title" />
    </>,
  );
  const title = screen.getByLabelText("Title");
  expect(press("n", {}, title)).toBe(true);
  press("ArrowUp", {}, title);
  expect(to.addTransaction).not.toHaveBeenCalled();
  expect(to.up).not.toHaveBeenCalled();
  press("Escape", {}, title);
  press("Enter", {}, title);
  press("k", { ctrlKey: true }, title);
  expect(to.close).toHaveBeenCalledOnce();
  expect(to.open).toHaveBeenCalledOnce();
  expect(to.search).toHaveBeenCalledOnce();
});

test("the newest answers first, and the one before it once it is gone", () => {
  const [screenClose, drawerClose, search] = [vi.fn(), vi.fn(), vi.fn()];
  const page = (isOpen: boolean) => (
    <>
      <Answers to={{ close: screenClose, search }} />
      {isOpen && <Answers to={{ close: drawerClose }} />}
    </>
  );
  const { rerender } = render(page(false));
  rerender(page(true));
  press("Escape");
  press("k", { ctrlKey: true });
  expect(drawerClose).toHaveBeenCalledOnce();
  expect(screenClose).not.toHaveBeenCalled();
  expect(search).toHaveBeenCalledOnce();
  rerender(page(false));
  press("Escape");
  expect(screenClose).toHaveBeenCalledOnce();
});

test("a key someone took, a held key and a key under a dialog do nothing", () => {
  const addTransaction = vi.fn();
  render(
    <>
      <Answers to={{ addTransaction }} />
      <button type="button" onKeyDown={(event) => event.preventDefault()} />
    </>,
  );
  press("n", {}, screen.getByRole("button"));
  press("n", { repeat: true });
  press("n", { altKey: true });
  render(<dialog open>Search</dialog>);
  press("n");
  expect(addTransaction).not.toHaveBeenCalled();
});

test("Enter on a button is the button's, and an answer with nothing to do leaves the key", () => {
  const open = vi.fn();
  render(
    <>
      <Answers to={{ open, down: () => false }} />
      <button type="button">Add</button>
    </>,
  );
  press("Enter", {}, screen.getByRole("button"));
  expect(open).not.toHaveBeenCalled();
  expect(press("ArrowDown")).toBe(true);
});

/** A part that opens, with what is in it. */
function Over({ kind, to, children }: OverProps) {
  const level = useLevel(kind);
  useKeys(to, level);
  return <LevelContext value={level}>{children}</LevelContext>;
}
interface OverProps {
  readonly kind: "drawer" | "popover" | "dialog";
  readonly to: KeyAnswers;
  readonly children?: ReactNode;
}

test("a popover answers before a drawer, and a drawer before the screen, whichever came last", () => {
  const [ofScreen, ofDrawer, ofPopover] = [vi.fn(), vi.fn(), vi.fn()];
  const page = (has: string, drawn = 0) => (
    <>
      {has.includes("popover") && <Over kind="popover" to={{ close: ofPopover }} />}
      {has.includes("drawer") && <Over key={drawn} kind="drawer" to={{ close: ofDrawer }} />}
      <Answers to={{ close: ofScreen }} />
    </>
  );
  // All of them come at once, and the drawer is drawn anew under the popover.
  const { rerender } = render(page("drawer popover"));
  rerender(page("drawer popover", 1));
  press("Escape");
  expect(ofPopover).toHaveBeenCalledOnce();
  rerender(page("drawer", 1));
  press("Escape");
  expect(ofDrawer).toHaveBeenCalledOnce();
  rerender(page(""));
  press("Escape");
  expect(ofScreen).toHaveBeenCalledOnce();
});

test("under an open dialog only what is in it answers", () => {
  const [ofPopover, ofForm, undo] = [vi.fn(), vi.fn(), vi.fn()];
  render(
    <>
      <Over kind="popover" to={{ close: ofPopover, undo }} />
      <dialog open>
        <Over kind="dialog" to={{}}>
          <Answers to={{ close: ofForm }} />
        </Over>
      </dialog>
    </>,
  );
  press("Escape");
  press("z", { ctrlKey: true });
  expect(ofForm).toHaveBeenCalledOnce();
  expect(ofPopover).not.toHaveBeenCalled();
  expect(undo).not.toHaveBeenCalled();
});
