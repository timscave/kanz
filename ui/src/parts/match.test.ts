import fc from "fast-check";
import { expect, test } from "vitest";
import { matching, plain } from "./match";

const NAMES = ["Vacation", "Car insurance", "Eating out", "Medical care", "Café du coin"];
const find = (typed: string) => matching(NAMES.map(plain), typed).map((index) => NAMES[index]);

test("a name that starts with it, then a word that does, then the others", () => {
  expect(find("ca")).toEqual(["Car insurance", "Café du coin", "Medical care", "Vacation"]);
});

test("accents and capitals make no difference", () => {
  expect(find("CAFE")).toEqual(["Café du coin"]);
  expect(find("  café ")).toEqual(["Café du coin"]);
});

test("nothing typed finds all, in their order", () => {
  expect(find("")).toEqual(NAMES);
});

test("every name found holds what was typed, and none is left out", () => {
  const text = fc.string({ unit: fc.constantFrom(..."abé E"), maxLength: 6 });
  fc.assert(
    fc.property(fc.array(text), text, (names, typed) => {
      const all = names.map(plain);
      const wanted = plain(typed.trim());
      const held = all.flatMap((name, index) => (name.includes(wanted) ? [index] : []));
      expect(matching(all, typed).sort((a, b) => a - b)).toEqual(held);
    }),
  );
});
