import { act } from "@testing-library/react";
import { vi } from "vitest";
import type {
  CheckResult,
  RestartResult,
  UpdateRelease,
  UpdateState,
  UpdatesShell,
} from "../updates/shell";

/** A release as the window finds it. */
export function release(version: string, extra: Partial<UpdateRelease> = {}): UpdateRelease {
  return {
    version,
    notes: "- **An update card.** It is in\n  the sidebar.\n- `kanz status` says more.",
    publishedAt: "2026-12-19T12:00:00Z",
    size: 91_000_000,
    page: `https://github.com/timscave/kanz/releases/tag/v${version}`,
    ...extra,
  };
}

/** The window's side: it holds a state, and tells who listens. */
export function fakeShell(first: UpdateState, forcedOff = false) {
  const listeners = new Set<(state: UpdateState) => void>();
  let now = first;
  let enabled = first.kind !== "disabled";
  const settings = () => ({ enabled, forcedOff });
  const shell = {
    read: vi.fn(async () => ({ version: "0.4.0", settings: settings() })),
    onState: vi.fn((listener: (state: UpdateState) => void) => {
      listeners.add(listener);
      listener(now);
      return () => void listeners.delete(listener);
    }),
    check: vi.fn(async (): Promise<CheckResult> => ({ ok: true, state: now })),
    download: vi.fn(async () => {}),
    retry: vi.fn(async () => {}),
    restart: vi.fn(async (): Promise<RestartResult> => ({ ok: true })),
    setEnabled: vi.fn(async (to: boolean) => {
      enabled = to;
      return settings();
    }),
  } satisfies UpdatesShell;
  const tell = (state: UpdateState) =>
    act(() => {
      now = state;
      for (const listener of listeners) listener(state);
    });
  return { shell, listeners, tell };
}
