import type { Problem, SyncView } from "../api/generated";

/** How long a state lasts before it is shown, so that a short one does not flicker. */
export const LASTS = 1000;

/** A connect that is under way, or was refused. It goes on when its form is closed. */
export interface Joining {
  /** The path of the file. The page never reads it. */
  readonly file: string;
  readonly waiting: boolean;
  /**
   * It failed in a way that may be a success all the same, such as an answer that was lost. Nobody
   * can connect again before the server has said how it ended.
   */
  readonly unsure?: boolean;
  /** Another budget is here: what the server said of it. The person chooses which one stays. */
  readonly choice?: Problem;
  /** Why it was refused otherwise. */
  readonly problem?: Problem;
}

const stateOf = ({ role, state, reason }: SyncView): string => `${role} ${state} ${reason}`;

/** How the budget here follows a main server, as the server says it. */
export class Syncing {
  readonly #changed: () => void;
  #latest: SyncView | undefined;
  #shown: SyncView | undefined;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #turn = 0;

  constructor(changed: () => void) {
    this.#changed = changed;
  }

  /** What is on the screen. Nothing while nobody knows. */
  get shown(): SyncView | undefined {
    return this.#shown;
  }

  /** Another number each time something was heard, so that an answer that comes late is known. */
  get turn(): number {
    return this.#turn;
  }

  /**
   * What the server says now. The words of one state follow at once, and so do the conflicts and another
   * role, which somebody asked for. Another state waits until it has lasted.
   */
  heard(view: SyncView) {
    const before = this.#latest;
    this.#turn += 1;
    this.#latest = view;
    const shown = this.#shown;
    if (!shown || shown.role !== view.role || stateOf(shown) === stateOf(view)) {
      this.#show();
    } else if (!this.#timer || !before || stateOf(before) !== stateOf(view)) {
      clearTimeout(this.#timer);
      this.#timer = setTimeout(() => this.#show(), LASTS);
    }
    this.#showCount(view.conflicts);
  }

  /**
   * The answer to what somebody did, asked at a turn. What was heard meanwhile is newer. Either way
   * the state of the answer is shown now, since somebody waited for it.
   */
  answered(view: SyncView, turn: number) {
    if (turn === this.#turn) this.heard(view);
    const latest = this.#latest;
    if (latest && latest !== this.#shown && stateOf(latest) === stateOf(view)) this.#show();
  }

  /** How many conflicts are left after a choice that was made here. */
  counted(conflicts: number) {
    if (this.#latest) this.#latest = { ...this.#latest, conflicts };
    this.#showCount(conflicts);
  }

  close() {
    clearTimeout(this.#timer);
    this.#timer = undefined;
  }

  /** The conflicts are no part of the state: their number does not wait for it. */
  #showCount(conflicts: number) {
    if (!this.#shown || this.#shown.conflicts === conflicts) return;
    this.#shown = { ...this.#shown, conflicts };
    this.#changed();
  }

  #show() {
    this.close();
    this.#shown = this.#latest;
    this.#changed();
  }
}
