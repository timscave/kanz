import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, test, vi } from "vitest";
import { GroupHeading } from "./GroupHeading";
import { List } from "./List";
import { Row, RowFigure, RowName } from "./Row";

const NAMES = ["Groceries", "Fuel", "Eating out"];

function Rows({ onOpen, selected }: { onOpen?: (name: string) => void; selected?: string }) {
  return (
    <>
      <button type="button">Before</button>
      <List label="Categories">
        <GroupHeading name="Everyday" />
        {NAMES.map((name) => (
          <Row key={name} selected={name === selected} onOpen={() => onOpen?.(name)}>
            <RowName>{name}</RowName>
            <RowFigure>10.00</RowFigure>
          </Row>
        ))}
      </List>
      <button type="button">After</button>
    </>
  );
}

const row = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name}`) });

test("Tab stops once in a list, and the arrows walk it", async () => {
  const user = userEvent.setup();
  render(<Rows />);
  await user.tab();
  await user.tab();
  expect(document.activeElement).toBe(row("Groceries"));
  await user.keyboard("{ArrowUp}{ArrowDown}");
  expect(document.activeElement).toBe(row("Fuel"));
  await user.keyboard("{End}{ArrowDown}");
  expect(document.activeElement).toBe(row("Eating out"));
  await user.tab();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "After" }));
  await user.tab({ shift: true });
  expect(document.activeElement).toBe(row("Eating out"));
  await user.keyboard("{Home}");
  expect(document.activeElement).toBe(row("Groceries"));
});

test("Enter and a click open a row", async () => {
  const user = userEvent.setup();
  const onOpen = vi.fn();
  render(<Rows onOpen={onOpen} />);
  await user.click(row("Fuel"));
  await user.keyboard("{ArrowDown}{Enter}");
  expect(onOpen.mock.calls).toEqual([["Fuel"], ["Eating out"]]);
});

test("the selected row says so, and is where Tab stops first", async () => {
  const user = userEvent.setup();
  render(<Rows selected="Fuel" />);
  expect(row("Fuel").getAttribute("aria-current")).toBe("true");
  await user.tab();
  await user.tab();
  expect(document.activeElement).toBe(row("Fuel"));
});

test("a heading that folds says whether it is folded", async () => {
  const user = userEvent.setup();
  const onFold = vi.fn();
  render(<GroupHeading name="Everyday" folded onFold={onFold} figure="480.00" />);
  const heading = screen.getByRole("button", { name: "Everyday" });
  expect(heading.getAttribute("aria-expanded")).toBe("false");
  await user.click(heading);
  expect(onFold).toHaveBeenCalledOnce();
});
