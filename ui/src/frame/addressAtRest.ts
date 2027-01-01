import { isPlain } from "../parts/roving";

/**
 * How long after the last arrow the address is written. A held key comes again after 30 to 100 ms, and
 * this is longer. So a walk writes at most once in this time: 66 times in 10 seconds, of the 200 that
 * Chromium takes.
 */
export const REST = 150;

/** The keys that walk a list, in `List` and `VirtualList`. */
const WALKS: ReadonlySet<string> = new Set([
  "ArrowDown",
  "ArrowUp",
  "PageDown",
  "PageUp",
  "Home",
  "End",
]);

type Written = Parameters<History["replaceState"]>;

/**
 * While the arrows walk a list, what is open beside it takes the place of the address at each line.
 * Chromium takes about 200 such changes in a short time and drops the rest (https://crbug.com/1038223).
 * So the one of an arrow is written once the arrows rest. The router and the screens have it at once:
 * only the browser hears of it later.
 *
 * Any other key and every press of the pointer write it before they do anything, so Esc, Enter, a click
 * and the keys for Back and for reloading find the address as it has to be.
 *
 * Call it once, before the router is made: the router writes through this history.
 */
export function writeAddressAtRest(page: Window): void {
  const { history } = page;
  const replace = history.replaceState.bind(history);
  const push = history.pushState.bind(history);
  let isWalking = false;
  let waiting: Written | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const forget = () => {
    clearTimeout(timer);
    waiting = undefined;
    isWalking = false;
  };
  const write = () => {
    const last = waiting;
    forget();
    if (last) replace(...last);
  };

  history.replaceState = (...next) => {
    if (!isWalking) return replace(...next);
    waiting = next;
    clearTimeout(timer);
    timer = setTimeout(write, REST);
  };
  history.pushState = (...next) => {
    // Back from the new entry comes to the last line of the walk.
    write();
    push(...next);
  };

  page.addEventListener(
    "keydown",
    (event) => {
      if (WALKS.has(event.key) && isPlain(event)) isWalking = true;
      else write();
    },
    { capture: true },
  );
  page.addEventListener("pointerdown", write, { capture: true });
  // The browser is at another entry by now, and that one has its own address.
  page.addEventListener("popstate", forget, { capture: true });
}
