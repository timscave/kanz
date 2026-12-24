import { render } from "@testing-library/react";
import { expect, test } from "vitest";
import { GoalTrack, Track } from "./Track";
import type { Amount } from "./types";

const units = (value: number): Amount => ({ milli: value * 1000, text: String(value) });
const drawn = (had: number, spent: number) => {
  const { container } = render(<Track had={units(had)} spent={units(spent)} />);
  const bar = container.querySelector<HTMLElement>(".track-bar");
  return {
    bar: Number.parseInt(bar?.style.width.replace("calc(", "") ?? "", 10),
    spent: container.querySelector("i")?.style.width,
    over: container.querySelector("u")?.style.width,
  };
};

test("150 px is 4 500.00, and no bar is longer", () => {
  expect(drawn(4500, 4500)).toEqual({ bar: 150, spent: "100%", over: undefined });
  expect(drawn(3300, 1650)).toEqual({ bar: 110, spent: "50%", over: undefined });
  expect(drawn(90_000, 0).bar).toBe(150);
  expect(drawn(10, 0).bar).toBe(3);
  expect(drawn(0, 0).bar).toBe(0);
});

test("what is overspent goes on past the end", () => {
  expect(drawn(300, 420)).toEqual({
    bar: 10,
    spent: "100%",
    over: "calc(4px * var(--track-zoom))",
  });
});

test("a goal fills by the share saved, and no further than its outline", () => {
  const share = (saved: number) =>
    render(<GoalTrack saved={units(saved)} wanted={units(1440)} />).container.querySelector("i")
      ?.style.width;
  expect(share(480)).toBe("33%");
  expect(share(2000)).toBe("100%");
  expect(share(-5)).toBe("0%");
});
