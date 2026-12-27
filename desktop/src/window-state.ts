/** The window's size and place, kept between launches. */

export interface Rect {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

export interface WindowState {
  readonly x?: number;
  readonly y?: number;
  readonly width: number;
  readonly height: number;
  readonly maximized: boolean;
}

/**
 * The smallest size it opens with, and the narrowest the page is drawn for. The window manager is not
 * told: one that tiles makes a window as narrow as it wants, and on Wayland Chromium would then keep
 * the page at the minimum and leave its right side outside of the window.
 */
export const MINIMUM = { width: 640, height: 480 };
const DEFAULT = { width: 1280, height: 800 };
/** How much of the title bar must be on a screen for the window to be dragged back. */
const GRIP = { width: 100, height: 40 };

const finite = (value: unknown): value is number => Number.isFinite(value);

function reachable(x: number, y: number, width: number, screen: Rect): boolean {
  const across = Math.min(x + width, screen.x + screen.width) - Math.max(x, screen.x);
  return across >= GRIP.width && y >= screen.y && y <= screen.y + screen.height - GRIP.height;
}

/**
 * What to open the window with, from whatever was saved and the screens there are now: never
 * smaller than the minimum, no larger than the largest screen, and placed only where its title bar
 * can be reached.
 */
export function restore(saved: unknown, screens: readonly Rect[]): WindowState {
  const state = (saved ?? {}) as Partial<Record<keyof WindowState, unknown>>;
  const clamp = (side: "width" | "height") => {
    const wanted = finite(state[side]) ? Math.round(state[side]) : DEFAULT[side];
    const largest = Math.max(0, ...screens.map((screen) => screen[side])) || wanted;
    return Math.max(MINIMUM[side], Math.min(wanted, largest));
  };
  const size = { width: clamp("width"), height: clamp("height") };
  const maximized = state.maximized === true;
  const { x, y } = state;
  if (!finite(x) || !finite(y)) return { ...size, maximized };
  const place = { x: Math.round(x), y: Math.round(y) };
  const seen = screens.some((screen) => reachable(place.x, place.y, size.width, screen));
  return seen ? { ...place, ...size, maximized } : { ...size, maximized };
}
