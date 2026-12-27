/** The state machine: each row of the design's table, then random sequences of events. */
import fc from "fast-check";
import { describe, expect, it } from "vitest";
import { apply, type Event, initial, type Machine } from "../src/updates/state.ts";
import type { UpdateRelease, UpdateState } from "../src/updates/types.ts";

const at = "2026-12-11T10:00:00.000Z";
const later = "2026-12-11T14:00:00.000Z";
const v = "0.2.1";
/** The release found: what the button and its notes show, kept from `available` to `error`. */
const found: UpdateRelease = {
  version: v,
  notes: "- Lessons in parts",
  publishedAt: "2026-12-10T09:00:00Z",
  size: 91_000_000,
  page: "https://github.com/timscave/kanz/releases/tag/v0.2.1",
};

const STATES: Record<UpdateState["kind"], UpdateState> = {
  unsupported: { kind: "unsupported", reason: "not an install" },
  disabled: { kind: "disabled" },
  idle: { kind: "idle", checkedAt: at },
  checking: { kind: "checking" },
  available: { kind: "available", ...found },
  downloading: {
    kind: "downloading",
    ...found,
    percent: 40,
    transferred: 36_400_000,
    total: 91_000_000,
  },
  ready: { kind: "ready", ...found },
  installing: { kind: "installing", ...found },
  error: { kind: "error", ...found, stage: "download", message: "no" },
};
const installError: UpdateState = { kind: "error", ...found, stage: "install", message: "no" };

const machine = (state: UpdateState): Machine => ({ state, checkedAt: at });
const reached = (state: UpdateState, ...events: Event[]) =>
  events.reduce(apply, machine(state)).state;

describe("each row of the design's table", () => {
  it("start-up: not an install this can update is unsupported, for good", () => {
    const start = initial("the AppImage's folder is read-only", true);
    expect(start.state).toEqual({
      kind: "unsupported",
      reason: "the AppImage's folder is read-only",
    });
    const events: Event[] = [
      { type: "toggled", enabled: true },
      { type: "check" },
      { type: "toggled", enabled: false },
    ];
    expect(events.reduce(apply, start)).toBe(start);
  });

  it("start-up: the toggle off is disabled, on is idle", () => {
    expect(initial(null, false).state).toEqual({ kind: "disabled" });
    expect(initial(null, true).state).toEqual({ kind: "idle", checkedAt: null });
  });

  it("any but unsupported: the toggle turned off is disabled", () => {
    for (const state of [...Object.values(STATES), installError]) {
      const to = reached(state, { type: "toggled", enabled: false });
      expect(to.kind).toBe(state.kind === "unsupported" ? "unsupported" : "disabled");
    }
  });

  it("disabled: the toggle turned on is idle, keeping the last check's time", () => {
    expect(reached(STATES.disabled, { type: "toggled", enabled: true })).toEqual({
      kind: "idle",
      checkedAt: at,
    });
  });

  it("idle: the timer, or Check now, is checking", () => {
    expect(reached(STATES.idle, { type: "check" })).toEqual({ kind: "checking" });
  });

  it("checking: no newer version is idle, with the time of the answer", () => {
    expect(reached(STATES.checking, { type: "checked", at: later, found: null })).toEqual({
      kind: "idle",
      checkedAt: later,
    });
  });

  it("checking: a failed check is idle, with the last answered check's time", () => {
    expect(reached(STATES.checking, { type: "check-failed", message: "no network" })).toEqual({
      kind: "idle",
      checkedAt: at,
    });
  });

  it("checking: a newer version is available, with its notes, date, size and page", () => {
    expect(reached(STATES.checking, { type: "checked", at: later, found })).toEqual({
      kind: "available",
      ...found,
    });
  });

  it("available: it waits, and only Download starts the download", () => {
    const others: Event[] = [
      { type: "check" },
      { type: "checked", at: later, found: null },
      { type: "check-failed", message: "no network" },
      { type: "progress", percent: 50, transferred: 1, total: 2 },
      { type: "downloaded" },
      { type: "download-failed", message: "no" },
      { type: "restart" },
      { type: "retry" },
    ];
    for (const event of others) expect(reached(STATES.available, event)).toBe(STATES.available);
    expect(reached(STATES.available, { type: "download" })).toEqual({
      kind: "downloading",
      ...found,
      percent: 0,
      transferred: 0,
      total: found.size,
    });
  });

  it("available: with no size in the manifest, the total is 0 until the download says", () => {
    const sizeless: UpdateState = { kind: "available", ...found, size: null };
    expect(reached(sizeless, { type: "download" })).toMatchObject({ total: 0, size: null });
  });

  it("available: the toggle turned off is disabled", () => {
    expect(reached(STATES.available, { type: "toggled", enabled: false })).toEqual({
      kind: "disabled",
    });
  });

  it("a download the cache already has: available, then Download and the file, is ready", () => {
    // The updater sends `download` itself when electron-updater's cache holds the file.
    expect(
      reached(
        STATES.checking,
        { type: "checked", at: later, found },
        { type: "download" },
        { type: "downloaded" },
      ),
    ).toEqual({ kind: "ready", ...found });
  });

  it("downloading: progress moves the percentage within 0 to 100, and the bytes", () => {
    const progress = (percent: number, transferred: number, total: number) =>
      reached(STATES.downloading, { type: "progress", percent, transferred, total });
    expect(progress(73, 66_430_000, 91_000_000)).toMatchObject({
      percent: 73,
      transferred: 66_430_000,
      total: 91_000_000,
    });
    expect(progress(140, 120, 100)).toMatchObject({ percent: 100, transferred: 100, total: 100 });
    expect(progress(-5, -1, -1)).toMatchObject({ percent: 0, transferred: 0, total: 0 });
  });

  it("downloading: the file whole with its sha512 matched is ready, with its notes", () => {
    expect(reached(STATES.downloading, { type: "downloaded" })).toEqual({
      kind: "ready",
      ...found,
    });
  });

  it("downloading: a failed download or a wrong sha512 is an error at the download", () => {
    expect(reached(STATES.downloading, { type: "download-failed", message: "damaged" })).toEqual({
      kind: "error",
      ...found,
      stage: "download",
      message: "damaged",
    });
  });

  it("ready: Restart to update is installing", () => {
    expect(reached(STATES.ready, { type: "restart" })).toEqual({ kind: "installing", ...found });
  });

  it("installing: a dismissed password dialog is ready again", () => {
    expect(reached(STATES.installing, { type: "install-cancelled" })).toEqual(STATES.ready);
  });

  it("installing: a failed install is an error at the install", () => {
    expect(reached(STATES.installing, { type: "install-failed", message: "apt-get" })).toEqual({
      kind: "error",
      ...found,
      stage: "install",
      message: "apt-get",
    });
  });

  it("installing: a release page is carried to the error, and dropped by Retry", () => {
    const page = "https://github.com/timscave/kanz/releases/tag/v0.2.1";
    const error = reached(STATES.installing, {
      type: "install-failed",
      message: "Could not get permission to install",
      releasePage: page,
    });
    expect(error).toEqual({
      kind: "error",
      ...found,
      stage: "install",
      message: "Could not get permission to install",
      releasePage: page,
    });
    expect(reached(error, { type: "retry" })).toEqual(STATES.ready);
  });

  it("installing: a successful install relaunches the app, which leaves the state alone", () => {
    // The app quits: no event follows.
    expect(reached(STATES.installing, { type: "check" })).toEqual(STATES.installing);
  });

  it("error at the download: Retry, or the next timer, is checking", () => {
    expect(reached(STATES.error, { type: "retry" })).toEqual({ kind: "checking" });
    expect(reached(STATES.error, { type: "check" })).toEqual({ kind: "checking" });
  });

  it("error at the download: a check after it that fails comes back to it, and says why", () => {
    const nextAfter = (event: Event) =>
      apply(apply({ state: STATES.error, checkedAt: at }, { type: "retry" }), event);
    const failed = nextAfter({ type: "check-failed", message: "No network" });
    expect(failed.state).toEqual({
      kind: "error",
      ...found,
      stage: "download",
      message: "No network",
    });
    // Once answered, the failure is forgotten: the next failed check is silent again.
    const idle = nextAfter({ type: "checked", at: later, found: null });
    const next = apply(apply(idle, { type: "check" }), { type: "check-failed", message: "x" });
    expect(next.state).toEqual({ kind: "idle", checkedAt: later });
  });

  it("error at the install: Retry is ready", () => {
    expect(reached(installError, { type: "retry" })).toEqual(STATES.ready);
    expect(reached(installError, { type: "check" })).toEqual(installError);
  });
});

/** Every change the table allows: `from|event` to the kinds it may reach. */
const ALLOWED: Record<string, readonly UpdateState["kind"][]> = {
  "idle|check": ["checking"],
  "checking|checked": ["idle", "available"],
  "checking|check-failed": ["idle", "error"],
  "available|download": ["downloading"],
  "downloading|progress": ["downloading"],
  "downloading|downloaded": ["ready"],
  "downloading|download-failed": ["error"],
  "ready|restart": ["installing"],
  "installing|install-cancelled": ["ready"],
  "installing|install-failed": ["error"],
  "error|retry": ["checking", "ready"],
  "error|check": ["checking"],
  "disabled|toggled": ["idle"],
};

const events: fc.Arbitrary<Event> = fc.oneof(
  fc.boolean().map((enabled): Event => ({ type: "toggled", enabled })),
  fc.constant<Event>({ type: "check" }),
  fc.option(fc.constantFrom("0.2.1", "0.3.0"), { nil: null }).map(
    (version): Event => ({
      type: "checked",
      at: later,
      found: version === null ? null : { ...found, version },
    }),
  ),
  fc.constant<Event>({ type: "check-failed", message: "no network" }),
  fc.constant<Event>({ type: "download" }),
  fc.tuple(fc.integer({ min: -10, max: 110 }), fc.nat(), fc.nat()).map(
    ([percent, transferred, total]): Event => ({
      type: "progress",
      percent,
      transferred,
      total,
    }),
  ),
  fc.constant<Event>({ type: "downloaded" }),
  fc.constant<Event>({ type: "download-failed", message: "no" }),
  fc.constant<Event>({ type: "restart" }),
  fc.constant<Event>({ type: "install-cancelled" }),
  fc.constant<Event>({ type: "install-failed", message: "no" }),
  fc.constant<Event>({ type: "retry" }),
);

describe("any sequence of events", () => {
  it("leaves a state only by its transitions", () => {
    fc.assert(
      fc.property(
        fc.option(fc.constant("not an install"), { nil: null }),
        fc.boolean(),
        fc.array(events, { maxLength: 60 }),
        (unsupported, enabled, sequence) => {
          let now = initial(unsupported, enabled);
          for (const event of sequence) {
            const next = apply(now, event);
            const from = now.state.kind;
            const to = next.state.kind;
            if (from === "unsupported") expect(next).toBe(now);
            else if (event.type === "toggled" && !event.enabled) expect(to).toBe("disabled");
            else if (next.state !== now.state) {
              const allowed = ALLOWED[`${from}|${event.type}`] ?? [];
              expect(allowed, `${from} --${event.type}--> ${to}`).toContain(to);
            }
            // A failed check lands in `idle` and shows nothing, but after a failed download, which
            // it comes back to.
            if (from === "checking" && event.type === "check-failed") {
              expect(to).toBe(now.failed === undefined ? "idle" : "error");
            }
            if (to !== "checking") expect(next.failed).toBeUndefined();
            // `disabled` asks for nothing: only the toggle moves it.
            if (from === "disabled" && event.type !== "toggled") expect(next).toBe(now);
            // The time of the last check changes only with an answer.
            if (event.type !== "checked") expect(next.checkedAt).toBe(now.checkedAt);
            if (next.state.kind === "downloading") {
              expect(next.state.percent).toBeGreaterThanOrEqual(0);
              expect(next.state.percent).toBeLessThanOrEqual(100);
              expect(next.state.transferred).toBeGreaterThanOrEqual(0);
              if (next.state.total > 0) {
                expect(next.state.transferred).toBeLessThanOrEqual(next.state.total);
              }
            }
            // From `available` to `error`, the state keeps the release it was found with.
            const before = now.state;
            const after = next.state;
            if ("notes" in before && "notes" in after && before.kind !== "error") {
              expect(after.notes).toBe(before.notes);
              expect(after.page).toBe(before.page);
            }
            now = next;
          }
        },
      ),
    );
  });
});
