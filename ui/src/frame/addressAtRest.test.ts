import * as fc from "fast-check";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { REST, writeAddressAtRest } from "./addressAtRest";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

/** The history of a browser, as far as the page uses it, and how often it was written to. */
function openPage() {
  const entries = ["/history"];
  const page = new EventTarget();
  let at = 0;
  let writes = 0;
  const history = {
    replaceState: (_state: unknown, _title: string, url: string) => {
      writes += 1;
      entries[at] = url;
    },
    pushState: (_state: unknown, _title: string, url: string) => {
      writes += 1;
      entries.splice(at + 1, entries.length, url);
      at += 1;
    },
  };
  Object.assign(page, { history });
  writeAddressAtRest(page as unknown as Window);
  return {
    entries,
    address: () => entries[at],
    writes: () => writes,
    press: (key: string, held = {}) =>
      page.dispatchEvent(Object.assign(new Event("keydown"), { key, ...held })),
    point: () => page.dispatchEvent(new Event("pointerdown")),
    replace: (url: string) => history.replaceState(null, "", url),
    push: (url: string) => history.pushState(null, "", url),
    back: () => {
      at = Math.max(0, at - 1);
      page.dispatchEvent(new Event("popstate"));
    },
  };
}

test("a held arrow writes the address once, when it rests", () => {
  const page = openPage();
  page.push("?open=0");
  for (let line = 1; line <= 300; line += 1) {
    page.press("ArrowDown");
    page.replace(`?open=${line}`);
    vi.advanceTimersByTime(REST - 1);
  }
  expect(page.address()).toBe("?open=0");
  vi.advanceTimersByTime(1);
  expect(page.address()).toBe("?open=300");
  expect(page.writes()).toBe(2);
});

test.each([
  ["Esc", (page: ReturnType<typeof openPage>) => page.press("Escape")],
  ["Enter", (page: ReturnType<typeof openPage>) => page.press("Enter")],
  [
    "the keys of Back",
    (page: ReturnType<typeof openPage>) => page.press("ArrowUp", { altKey: true }),
  ],
  ["the pointer", (page: ReturnType<typeof openPage>) => page.point()],
])("%s writes the address first, and the next change is written at once", (_, press) => {
  const page = openPage();
  page.press("ArrowDown");
  page.replace("?open=1");
  expect(page.address()).toBe("/history");
  press(page);
  expect(page.address()).toBe("?open=1");
  page.replace("/history");
  expect(page.address()).toBe("/history");
  vi.advanceTimersByTime(REST);
  expect(page.address()).toBe("/history");
});

test("a new entry leaves the last line of the walk behind it", () => {
  const page = openPage();
  page.press("ArrowDown");
  page.replace("?open=1");
  page.push("/spending");
  expect(page.entries).toEqual(["?open=1", "/spending"]);
});

test("Back in the middle of a walk leaves the entry it comes to as it was", () => {
  const page = openPage();
  page.push("?open=0");
  page.press("ArrowDown");
  page.replace("?open=1");
  page.back();
  vi.advanceTimersByTime(REST);
  expect(page.address()).toBe("/history");
});

test("whatever is pressed in whatever order, the address is the one of the page once the keys rest", () => {
  const url = fc.nat({ max: 999 }).map((id) => `?open=${id}`);
  const step = fc.oneof(
    { weight: 5, arbitrary: fc.record({ did: fc.constant("walk" as const), url }) },
    fc.record({ did: fc.constantFrom("replace" as const, "push" as const), url }),
    fc.record({ did: fc.constantFrom("other key" as const, "point" as const, "back" as const) }),
    fc.record({ did: fc.constant("wait" as const), ms: fc.nat({ max: REST * 2 }) }),
  );
  fc.assert(
    fc.property(fc.array(step, { maxLength: 60 }), (steps) => {
      const page = openPage();
      let shown = page.address();
      for (const one of steps) {
        if (one.did === "walk") page.press("ArrowDown");
        if (one.did === "other key") page.press("a");
        if (one.did === "point") page.point();
        if (one.did === "wait") vi.advanceTimersByTime(one.ms);
        if (one.did === "walk" || one.did === "replace") page.replace(one.url);
        if (one.did === "push") page.push(one.url);
        if ("url" in one) shown = one.url;
        if (one.did === "back") {
          page.back();
          shown = page.address();
        }
        // Only a walk is ahead of the address, and a change right after it.
        if (!["walk", "replace", "wait"].includes(one.did)) expect(page.address()).toBe(shown);
      }
      vi.advanceTimersByTime(REST);
      expect(page.address()).toBe(shown);
    }),
  );
});
