import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRef, useState } from "react";
import { expect, test, vi } from "vitest";
import { useKeys } from "../frame/keys";
import { Button } from "./Button";
import { Drawer } from "./Drawer";
import { AmountField, Segmented, TextField } from "./Fields";
import { Modal } from "./Modal";
import { Popover } from "./Popover";
import { Select } from "./Select";

const OPTIONS = [
  { id: 1, name: "Groceries" },
  { id: 2, name: "Vacation" },
];
const KINDS = [
  { id: "spending", name: "Spending" },
  { id: "income", name: "Income" },
] as const;

interface FormProps {
  readonly onClose: () => void;
  readonly onSubmit?: () => void;
  readonly asks?: boolean;
}

function Form({ onClose, onSubmit = () => {}, asks }: FormProps) {
  const [kind, setKind] = useState<"spending" | "income">("spending");
  const [from, setFrom] = useState<string | number>(1);
  const [isMoving, setMoving] = useState(false);
  const button = useRef<HTMLSpanElement>(null);
  return (
    <Modal
      title="New transaction"
      onClose={onClose}
      onSubmit={onSubmit}
      foot={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button look="main" type="submit">
            Add
          </Button>
        </>
      }
    >
      {asks ? (
        <p>Shall it be replaced?</p>
      ) : (
        <>
          <Segmented label="Kind" options={KINDS} value={kind} onChange={setKind} />
          <AmountField label="Amount" value="1" onChange={() => {}} autoFocus />
          <Select label="From" options={OPTIONS} value={from} onChange={setFrom} />
          <span ref={button}>
            <Button onClick={() => setMoving(true)}>Move</Button>
          </span>
          {isMoving && (
            <Popover
              title="Move money"
              anchor={() => button.current}
              onClose={() => setMoving(false)}
              foot={<Button onClick={() => setMoving(false)}>Not now</Button>}
            >
              <AmountField look="line" label="How much" value="2" onChange={() => {}} autoFocus />
            </Popover>
          )}
        </>
      )}
    </Modal>
  );
}

function Screen(props: Omit<FormProps, "onClose"> & { readonly onKey?: () => void }) {
  const { onKey, ...form } = props;
  const [open, setOpen] = useState(false);
  useKeys({ addTransaction: onKey, close: onKey });
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Add transaction
      </button>
      {open && <Form {...form} onClose={() => setOpen(false)} />}
    </>
  );
}
const opener = () => screen.getByRole("button", { name: "Add transaction" });
const modal = () => screen.queryByRole("dialog", { name: "New transaction" });
/** The browser turns Esc into this event, unless the page took the key. */
const pressEsc = () => {
  const target = document.activeElement ?? document.body;
  if (!fireEvent.keyDown(target, { key: "Escape" })) return;
  act(() => void modal()?.dispatchEvent(new Event("cancel", { cancelable: true })));
};

test("the focus goes to the field that asks for it, and back", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener());
  expect(document.activeElement).toBe(screen.getByLabelText("Amount"));
  pressEsc();
  expect(modal()).toBeNull();
  expect(document.activeElement).toBe(opener());
  await user.click(opener());
  await user.click(screen.getByRole("button", { name: "Cancel" }));
  expect(modal()).toBeNull();
  expect(document.activeElement).toBe(opener());
});

test("a question has the focus itself, so Enter answers nothing", async () => {
  const user = userEvent.setup();
  const submit = vi.fn();
  render(<Screen asks onSubmit={submit} />);
  await user.click(opener());
  expect(document.activeElement).toBe(modal());
  await user.keyboard("{Enter}");
  expect(submit).not.toHaveBeenCalled();
});

test("Tab stays inside, both ways", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener());
  const seen = new Set<Element | null>();
  for (let at = 0; at < 14; at += 1) {
    await user.tab({ shift: at >= 7 });
    expect(modal()?.contains(document.activeElement)).toBe(true);
    seen.add(document.activeElement);
  }
  // The kind that is chosen, the amount, the list and three buttons.
  expect(seen.size).toBe(6);
  screen.getByRole("button", { name: "Add" }).focus();
  await user.tab();
  expect(document.activeElement).toBe(screen.getByLabelText("Spending"));
  await user.tab({ shift: true });
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Add" }));
});

test("Enter in a field and the button commit it, and a click beside it changes nothing", async () => {
  const user = userEvent.setup();
  const submit = vi.fn();
  render(<Screen onSubmit={submit} />);
  await user.click(opener());
  await user.keyboard("{Enter}");
  await user.click(screen.getByRole("button", { name: "Add" }));
  expect(submit).toHaveBeenCalledTimes(2);
  await user.click(modal() as HTMLElement);
  expect(modal()).not.toBeNull();
  expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
});

test("no key of the page answers behind it", async () => {
  const user = userEvent.setup();
  const onKey = vi.fn();
  render(<Screen onKey={onKey} />);
  await user.click(opener());
  screen.getByRole("button", { name: "Cancel" }).focus();
  await user.keyboard("n");
  pressEsc();
  expect(onKey).not.toHaveBeenCalled();
  expect(modal()).toBeNull();
  await user.keyboard("n");
  expect(onKey).toHaveBeenCalledOnce();
});

test("Esc closes the newest: the list, the popover in the modal, then the modal", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener());
  await user.click(screen.getByRole("button", { name: "Move" }));
  const popover = () => screen.queryByRole("dialog", { name: "Move money" });
  // It is in the modal, as nothing outside of it can be used.
  expect(modal()?.contains(popover())).toBe(true);
  expect(document.activeElement).toBe(screen.getByLabelText("How much"));
  pressEsc();
  expect(popover()).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Move" }));
  await user.click(screen.getByRole("combobox"));
  pressEsc();
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(modal()).not.toBeNull();
  pressEsc();
  expect(modal()).toBeNull();
});

interface OverDrawerProps {
  readonly onDrawer: () => void;
  readonly onModal: () => void;
  readonly onClose: () => void;
}

/** A form in a drawer, with a button that opens another in a modal. */
function OverDrawer({ onDrawer, onModal, onClose }: OverDrawerProps) {
  const [name, setName] = useState("");
  const [open, setOpen] = useState(false);
  return (
    <Drawer title="Vacation" onClose={onClose} onSubmit={onDrawer}>
      <TextField label="Name" value={name} onChange={setName} />
      <Button onClick={() => setOpen(true)}>Add transaction</Button>
      {open && <Form onClose={() => setOpen(false)} onSubmit={onModal} />}
    </Drawer>
  );
}

test("Tab past the end of a popover in it goes on from the button of the popover", async () => {
  const user = userEvent.setup();
  render(<Screen />);
  await user.click(opener());
  await user.click(screen.getByRole("button", { name: "Move" }));
  const last = screen.getByRole("button", { name: "Not now" });
  last.focus();
  // The browser goes on from there.
  expect(fireEvent.keyDown(last, { key: "Tab" })).toBe(true);
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Move" }));
});

test("over the form of a drawer: what was typed waits, and each commits its own", async () => {
  const user = userEvent.setup();
  const [ofDrawer, ofModal, closeDrawer] = [vi.fn(), vi.fn(), vi.fn()];
  render(<OverDrawer onDrawer={ofDrawer} onModal={ofModal} onClose={closeDrawer} />);
  await user.type(screen.getByLabelText("Name"), "Summer");
  await user.click(opener());
  await user.keyboard("{Enter}");
  expect(ofModal).toHaveBeenCalledOnce();
  expect(ofDrawer).not.toHaveBeenCalled();
  pressEsc();
  expect(modal()).toBeNull();
  expect(closeDrawer).not.toHaveBeenCalled();
  expect(screen.getByLabelText<HTMLInputElement>("Name").value).toBe("Summer");
  pressEsc();
  expect(closeDrawer).toHaveBeenCalledOnce();
});
