import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import fc from "fast-check";
import { expect, test, vi } from "vitest";
import { Row, RowName } from "./Row";
import { itemAt, VirtualList } from "./VirtualList";

const ITEMS = Array.from({ length: 30_000 }, (_, id) => ({ id, name: `Line ${id}` }));
type Item = (typeof ITEMS)[number];

function Lines({ onOpen, selected }: { onOpen?: (id: number) => void; selected?: number }) {
  return (
    <VirtualList
      label="Transactions"
      items={ITEMS}
      keyOf={(item) => item.id}
      selected={selected}
      startsGroup={everyHundred}
      heading={(item) => <h3>From {item.id}</h3>}
      row={(item) => (
        <Row onOpen={() => onOpen?.(item.id)} selected={item.id === selected}>
          <RowName>{item.name}</RowName>
        </Row>
      )}
    />
  );
}
const everyHundred = (item: Item) => item.id % 100 === 0;
const line = (id: number) => screen.getByRole("button", { name: `Line ${id}` });

test("only the lines in view are drawn, and the list says how many there are", () => {
  render(<Lines />);
  const drawn = screen.getAllByRole("listitem");
  expect(drawn.length).toBeLessThan(60);
  expect(drawn[0]?.getAttribute("aria-setsize")).toBe("30000");
  expect(drawn[1]?.getAttribute("aria-posinset")).toBe("2");
  expect(screen.getByRole("list", { name: "Transactions" }).style.height).toBe(
    `${30_000 * 31 + 300 * 39.75}px`,
  );
  expect(screen.getByRole("heading").textContent).toBe("From 0");
});

test("the keys walk the whole list, drawn or not", async () => {
  const user = userEvent.setup();
  const onOpen = vi.fn();
  render(<Lines onOpen={onOpen} />);
  await user.tab();
  expect(document.activeElement).toBe(line(0));
  await user.keyboard("{ArrowDown}{ArrowDown}{Enter}");
  expect(onOpen).toHaveBeenLastCalledWith(2);
  await user.keyboard("{End}");
  expect(document.activeElement).toBe(line(29_999));
  await user.keyboard("{ArrowUp}{Enter}");
  expect(onOpen).toHaveBeenLastCalledWith(29_998);
  await user.keyboard("{PageUp}");
  expect(Number(document.activeElement?.closest("li")?.dataset.index)).toBeLessThan(29_990);
  await user.keyboard("{Home}");
  expect(document.activeElement).toBe(line(0));
});

test("Tab stops once, at the selected line", async () => {
  const user = userEvent.setup();
  render(<Lines selected={7} />);
  await user.tab();
  expect(document.activeElement).toBe(line(7));
  await user.tab();
  expect(document.activeElement).toBe(document.body);
});

test("the item at a height is the last one that starts there or above", () => {
  const heights = fc.array(fc.constantFrom(31, 70), { minLength: 1, maxLength: 50 });
  fc.assert(
    fc.property(heights, fc.nat(4000), (all, top) => {
      const tops = new Float64Array(all.length + 1);
      all.forEach((height, index) => {
        tops[index + 1] = (tops[index] ?? 0) + height;
      });
      const starts = [...tops.slice(0, -1)];
      expect(itemAt(tops, top)).toBe(starts.findLastIndex((start) => start <= top));
    }),
  );
});
