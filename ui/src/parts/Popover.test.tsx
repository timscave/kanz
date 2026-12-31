import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import fc from "fast-check";
import { StrictMode, useState } from "react";
import { expect, test, vi } from "vitest";
import { Page } from "../frame/Page";
import { Button } from "./Button";
import { Drawer } from "./Drawer";
import { AmountField } from "./Fields";
import { openRow } from "./focus";
import { List } from "./List";
import { Popover, placeBy } from "./Popover";
import { Row, RowName } from "./Row";

const number = (min: number, max: number) => fc.double({ min, max, noNaN: true });

test("it stays in the window wherever its row is, and off the row when there is room", () => {
  fc.assert(
    fc.property(
      number(320, 2000),
      number(300, 1400),
      number(100, 340),
      number(60, 280),
      number(-0.5, 1.5),
      number(-0.5, 1.5),
      (across, down, wide, tall, x, y) => {
        const window = { width: Math.max(across, wide + 16), height: down };
        const [left, top] = [x * window.width, y * down];
        const at = placeBy({ left, top, bottom: top + 31 }, { width: wide, height: tall }, window);
        expect(at.left).toBeGreaterThanOrEqual(8);
        expect(at.top).toBeGreaterThanOrEqual(8);
        expect(at.left + wide).toBeLessThanOrEqual(window.width - 8 + 1e-6);
        expect(at.top + tall).toBeLessThanOrEqual(down - 8 + 1e-6);
        const isInView = top >= 0 && top + 31 <= down;
        const hasRoom = top + 31 + 4 + tall <= down - 8 || top - 4 - tall >= 8;
        const isOff = at.top >= top + 31 || at.top + tall <= top;
        if (isInView && hasRoom) expect(isOff).toBe(true);
      },
    ),
  );
});

const SIZE = { width: 320, height: 170 };
const WINDOW = { width: 1280, height: 800 };
const rowAt = (top: number, left = 268) => ({ left, top, bottom: top + 31 });

test.each([
  ["under a row", rowAt(300), { left: 268, top: 335 }],
  ["above one at the bottom", rowAt(760), { left: 268, top: 586 }],
  ["under one at the top", rowAt(0), { left: 268, top: 35 }],
  ["off the right edge", rowAt(300, 1200), { left: 952, top: 335 }],
  ["off the left edge", rowAt(300, -40), { left: 8, top: 335 }],
  ["at the edge when its row was scrolled away", rowAt(-400), { left: 268, top: 8 }],
  ["at the other edge", rowAt(1400), { left: 268, top: 622 }],
])("%s", (_, anchor, place) => {
  expect(placeBy(anchor, SIZE, WINDOW)).toEqual(place);
});

test("in a low window it covers a part of the row and is whole", () => {
  expect(placeBy(rowAt(100), SIZE, { width: 640, height: 240 })).toEqual({ left: 268, top: 62 });
});

interface ScreenProps {
  readonly onSubmit?: () => void;
  readonly onClose?: () => void;
}

/** A list with a drawer, and the button in the drawer that opens the popover on the row. */
function Screen({ onSubmit, onClose }: ScreenProps) {
  const [open, setOpen] = useState(false);
  const [drawn, setDrawn] = useState(0);
  const close = () => {
    onClose?.();
    setOpen(false);
  };
  return (
    <main>
      <Page
        drawer={
          <Drawer key={drawn} title="Groceries" onClose={() => {}}>
            <Button onClick={() => setOpen(true)}>Assign</Button>
          </Drawer>
        }
      >
        <List label="Categories">
          {["Fuel", "Groceries"].map((name) => (
            <Row key={name} selected={name === "Groceries"} onOpen={() => {}}>
              <RowName>{name}</RowName>
            </Row>
          ))}
        </List>
        <button type="button" onClick={() => setDrawn(drawn + 1)}>
          Somebody else changes it
        </button>
        <p>Nothing to press</p>
      </Page>
      {open && (
        <Popover
          title="Assign to Groceries"
          anchor={openRow}
          onClose={close}
          onSubmit={() => {
            onSubmit?.();
            close();
          }}
          foot={
            <>
              <Button onClick={close}>Cancel</Button>
              <Button look="main" type="submit">
                Assign it
              </Button>
            </>
          }
        >
          <AmountField look="line" label="Amount" value="1" onChange={() => {}} autoFocus />
        </Popover>
      )}
    </main>
  );
}
const opener = () => screen.getByRole("button", { name: "Assign" });
const popover = () => screen.queryByRole("dialog", { name: "Assign to Groceries" });
const field = () => screen.getByLabelText("Amount");

test.each([
  ["once", Screen],
  [
    "twice, as in development",
    (props: ScreenProps) => (
      <StrictMode>
        <Screen {...props} />
      </StrictMode>
    ),
  ],
])("the focus goes to the field, and back on Esc and on Enter, drawn %s", async (_, Drawn) => {
  const user = userEvent.setup();
  const submit = vi.fn();
  render(<Drawn onSubmit={submit} />);
  await user.click(opener());
  expect(document.activeElement).toBe(field());
  await user.keyboard("{Escape}");
  expect(popover()).toBeNull();
  // The drawer under it stays.
  expect(screen.getByRole("region", { name: "Groceries" })).toBeDefined();
  expect(document.activeElement).toBe(opener());
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(field());
  await user.keyboard("{Enter}");
  expect(submit).toHaveBeenCalledOnce();
  expect(popover()).toBeNull();
  expect(document.activeElement).toBe(opener());
});

test("a press on nothing closes it and gives the focus back", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener());
  await user.click(screen.getByText("Assign to Groceries"));
  expect(popover()).not.toBeNull();
  await user.click(screen.getByText("Nothing to press"));
  expect(popover()).toBeNull();
  expect(document.activeElement).toBe(opener());
});

test("a press on something else closes it and does what it is for", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener());
  await user.click(screen.getByRole("button", { name: "Fuel" }));
  expect(popover()).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Fuel" }));
});

test("a second press on its button closes it, and a third opens it again", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener());
  await user.click(opener());
  expect(popover()).toBeNull();
  await user.click(opener());
  expect(popover()).not.toBeNull();
});

test("Tab past its end goes on from its button, and Shift Tab back to it", async () => {
  render(<Screen />);
  const user = userEvent.setup();
  await user.click(opener());
  screen.getByRole("button", { name: "Assign it" }).focus();
  // The browser goes on from where the focus is by then.
  const last = document.activeElement as Element;
  expect(fireEvent.keyDown(last, { key: "Tab" })).toBe(true);
  expect(popover()).toBeNull();
  expect(document.activeElement).toBe(opener());
  await user.click(opener());
  expect(fireEvent.keyDown(field(), { key: "Tab", shiftKey: true })).toBe(false);
  expect(popover()).toBeNull();
  expect(document.activeElement).toBe(opener());
});

test("it stays while the window itself loses the focus", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener());
  fireEvent.blur(field());
  expect(popover()).not.toBeNull();
});

test("a drawer that is drawn anew under it takes neither the focus nor its Esc", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener());
  act(() => screen.getByRole("button", { name: /^Somebody else/ }).click());
  expect(document.activeElement).toBe(field());
  await user.keyboard("{Escape}");
  expect(popover()).toBeNull();
  // Its button is gone, so the row has the focus.
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Groceries" }));
});
