import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { type ReactNode, useState } from "react";
import { MemoryRouter } from "react-router";
import { expect, test, vi } from "vitest";
import { Frame } from "../frame/Frame";
import { Page } from "../frame/Page";
import { Button } from "./Button";
import { Drawer } from "./Drawer";
import { AmountField } from "./Fields";
import { List } from "./List";
import { Row, RowName } from "./Row";
import { Select } from "./Select";
import { VirtualList } from "./VirtualList";

const NAMES = ["Groceries", "Fuel", "Eating out", "Household"];
const OPTIONS = NAMES.map((name) => ({ id: name, name }));

interface ListOfProps {
  readonly open: string | undefined;
  readonly onOpen: (name: string) => void;
  readonly onWalk: ((name: string) => void) | undefined;
}

function Short({ open, onOpen, onWalk }: ListOfProps) {
  return (
    <List label="Categories" onWalk={onWalk}>
      {NAMES.map((name) => (
        <Row key={name} id={name} selected={name === open} onOpen={() => onOpen(name)}>
          <RowName>{name}</RowName>
        </Row>
      ))}
    </List>
  );
}

function Long({ open, onOpen, onWalk }: ListOfProps) {
  return (
    <VirtualList
      label="Categories"
      items={NAMES}
      keyOf={(name) => name}
      onWalk={onWalk}
      row={(name) => (
        <Row selected={name === open} onOpen={() => onOpen(name)}>
          <RowName>{name}</RowName>
        </Row>
      )}
    />
  );
}

/** A screen as the ones that have a list: the arrows bring the drawer along once it is open. */
function Screen({ of: ListOf = Short, form }: { of?: typeof Short; form?: () => void }) {
  const [open, setOpen] = useState<{ name: string; beside: boolean }>();
  const [from, setFrom] = useState<string | number>("Fuel");
  const close = () => setOpen(undefined);
  return (
    <Page
      drawer={
        open && (
          <Drawer
            key={open.name}
            title={open.name}
            words="Everyday"
            beside={open.beside}
            onClose={close}
            onSubmit={form}
            foot={
              form && (
                <>
                  <Button onClick={close}>Cancel</Button>
                  <Button look="main" type="submit">
                    Save changes
                  </Button>
                </>
              )
            }
          >
            {form && <AmountField label="Amount" value="1" onChange={() => {}} autoFocus />}
            <Select label="From" options={OPTIONS} value={from} onChange={setFrom} />
          </Drawer>
        )
      }
    >
      <ListOf
        open={open?.name}
        onOpen={(name) => setOpen({ name, beside: false })}
        onWalk={open && ((name) => setOpen({ name, beside: true }))}
      />
    </Page>
  );
}
const show = (page: ReactNode) =>
  render(
    <MemoryRouter>
      <Frame>{page}</Frame>
    </MemoryRouter>,
  );
const row = (name: string) => screen.getByRole("button", { name });
const drawer = (name?: string) => screen.queryByRole("region", { name: name ?? /^(?!Categories)/ });

test("the focus goes into the drawer, and back to the row on Esc and with the cross", async () => {
  const user = userEvent.setup();
  show(<Screen />);
  row("Fuel").focus();
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(drawer("Fuel"));
  await user.keyboard("{Escape}");
  expect(drawer()).toBeNull();
  expect(document.activeElement).toBe(row("Fuel"));
  await user.click(row("Groceries"));
  await user.click(screen.getByRole("button", { name: "Close" }));
  expect(drawer()).toBeNull();
  expect(document.activeElement).toBe(row("Groceries"));
});

test("Tab comes to what the drawer is for first, and to the cross at the end", async () => {
  const user = userEvent.setup();
  show(
    <Page
      drawer={
        <Drawer title="Fuel" onClose={() => {}} foot={<Button>Change it</Button>}>
          <Button>Assign</Button>
        </Drawer>
      }
    >
      {null}
    </Page>,
  );
  for (const name of ["Assign", "Change it", "Close"]) {
    await user.keyboard("{Tab}");
    expect(document.activeElement).toBe(screen.getByRole("button", { name }));
  }
});

test("opening another in its place goes back to that one", async () => {
  const user = userEvent.setup();
  show(<Screen />);
  await user.click(row("Fuel"));
  await user.click(row("Household"));
  expect(document.activeElement).toBe(drawer("Household"));
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(row("Household"));
});

test.each([
  ["List", Short],
  ["VirtualList", Long],
])("the arrows walk a %s and the drawer follows, until Enter goes into it", async (_, of) => {
  const user = userEvent.setup();
  show(<Screen of={of} />);
  row("Groceries").focus();
  await user.keyboard("{ArrowDown}");
  // Nothing is open, so the arrows open nothing.
  expect(drawer()).toBeNull();
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(drawer("Fuel"));
  // An arrow in the drawer goes to the open row, and the next ones on from there.
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(row("Fuel"));
  await user.keyboard("{ArrowDown}");
  expect(drawer("Eating out")).not.toBeNull();
  expect(document.activeElement).toBe(row("Eating out"));
  await user.keyboard("{ArrowDown}{ArrowDown}");
  expect(drawer("Household")).not.toBeNull();
  expect(document.activeElement).toBe(row("Household"));
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(drawer("Household"));
  await user.keyboard("{Escape}");
  expect(drawer()).toBeNull();
  expect(document.activeElement).toBe(row("Household"));
});

test("Esc closes the drawer while the focus is in the list, and leaves it there", async () => {
  const user = userEvent.setup();
  show(<Screen />);
  await user.click(row("Fuel"));
  await user.keyboard("{ArrowDown}{ArrowDown}{Escape}");
  expect(drawer()).toBeNull();
  expect(document.activeElement).toBe(row("Eating out"));
});

test("a form in it has no cross, starts at its field, and Enter and the foot commit it", async () => {
  const user = userEvent.setup();
  const save = vi.fn();
  show(<Screen form={save} />);
  await user.click(row("Fuel"));
  expect(screen.queryByRole("button", { name: "Close" })).toBeNull();
  expect(document.activeElement).toBe(screen.getByLabelText("Amount"));
  await user.keyboard("{Enter}");
  expect(save).toHaveBeenCalledTimes(1);
  await user.click(screen.getByRole("button", { name: "Save changes" }));
  expect(save).toHaveBeenCalledTimes(2);
  await user.click(screen.getByRole("button", { name: "Cancel" }));
  expect(document.activeElement).toBe(row("Fuel"));
});

test("Esc closes an open list first, and the drawer after", async () => {
  const user = userEvent.setup();
  show(<Screen />);
  await user.click(row("Fuel"));
  await user.click(screen.getByRole("combobox"));
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(drawer("Fuel")).not.toBeNull();
  await user.keyboard("{Escape}");
  expect(drawer()).toBeNull();
});

/** Its button goes away with what it opens. */
function Gone() {
  const [open, setOpen] = useState(false);
  return (
    <Page
      drawer={
        open && (
          <Drawer title="Fuel" onClose={() => setOpen(false)}>
            <p>Nothing</p>
          </Drawer>
        )
      }
    >
      {!open && (
        <button type="button" onClick={() => setOpen(true)}>
          Next
        </button>
      )}
      <Short open="Fuel" onOpen={() => {}} onWalk={undefined} />
    </Page>
  );
}

test("the focus goes to the open row when what opened it is gone", async () => {
  const user = userEvent.setup();
  show(<Gone />);
  await user.click(screen.getByRole("button", { name: "Next" }));
  await user.keyboard("{Escape}");
  expect(document.activeElement).toBe(row("Fuel"));
});

test("what it is has its group and its figure, on a ground when it is overspent", () => {
  render(
    <Drawer title="Eating out" words="Everyday" figure="−120.00" tone="bad" onClose={() => {}}>
      <p>Nothing</p>
    </Drawer>,
  );
  expect(screen.getByRole("heading", { level: 2, name: "Eating out" })).toBeDefined();
  expect(screen.getByText("−120.00").className).toBe("chip bad");
  expect(drawer("Eating out")?.textContent).toContain("Everyday");
});
