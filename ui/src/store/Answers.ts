import type { Rules, RulesAnswer } from "./rules";

interface Kept {
  turn: number;
  readonly text: string;
  readonly answer: RulesAnswer<unknown>;
}

/** More answers than any screen shows at once. */
const MOST = 400;

/** `after`, with each part that is as it was in `before` taken from there. */
function sharing(before: unknown, after: unknown): unknown {
  if (before === after) return before;
  if (typeof before !== "object" || typeof after !== "object" || !before || !after) return after;
  if (Array.isArray(before) !== Array.isArray(after)) return after;
  const old = before as Record<string, unknown>;
  const parts = after as Record<string, unknown>;
  const names = Object.keys(parts);
  let isSame = names.length === Object.keys(old).length;
  for (const name of names) {
    parts[name] = sharing(old[name], parts[name]);
    if (parts[name] !== old[name]) isSame = false;
  }
  return isSame ? before : after;
}

/** The answers of the module, each worked out once for a state of the budget. */
export class Answers {
  readonly #rules: Rules;
  readonly #kept = new Map<string, Kept>();

  constructor(rules: Rules) {
    this.#rules = rules;
  }

  /**
   * The same object until the answer is another one, and in another one the same objects for the
   * parts that did not change, so that what did not change is not drawn.
   */
  get<T>(question: object, turn: number): RulesAnswer<T> {
    const key = JSON.stringify(question);
    const kept = this.#kept.get(key);
    if (kept?.turn === turn) return kept.answer as RulesAnswer<T>;
    const text = this.#rules.text(key);
    if (kept?.text === text) {
      kept.turn = turn;
      return kept.answer as RulesAnswer<T>;
    }
    const answer = sharing(kept?.answer, JSON.parse(text)) as RulesAnswer<T>;
    this.#kept.delete(key);
    this.#kept.set(key, { turn, text, answer });
    if (this.#kept.size > MOST) this.#kept.delete(this.#kept.keys().next().value ?? key);
    return answer;
  }
}
