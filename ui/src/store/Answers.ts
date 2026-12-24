import type { Rules, RulesAnswer } from "./rules";

interface Kept {
  turn: number;
  readonly text: string;
  readonly answer: RulesAnswer<unknown>;
}

/** More answers than any screen shows at once. */
const MOST = 400;

/** The answers of the module, each worked out once for a state of the budget. */
export class Answers {
  readonly #rules: Rules;
  readonly #kept = new Map<string, Kept>();

  constructor(rules: Rules) {
    this.#rules = rules;
  }

  /** The same object until the answer is another one, so that what did not change is not drawn. */
  get<T>(question: object, turn: number): RulesAnswer<T> {
    const key = JSON.stringify(question);
    const kept = this.#kept.get(key);
    if (kept?.turn === turn) return kept.answer as RulesAnswer<T>;
    const text = this.#rules.text(key);
    if (kept?.text === text) {
      kept.turn = turn;
      return kept.answer as RulesAnswer<T>;
    }
    const answer: RulesAnswer<T> = JSON.parse(text);
    this.#kept.delete(key);
    this.#kept.set(key, { turn, text, answer });
    if (this.#kept.size > MOST) this.#kept.delete(this.#kept.keys().next().value ?? key);
    return answer;
  }
}
