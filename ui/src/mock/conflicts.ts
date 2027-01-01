import type { Conflict, Moment, Problem, Theirs, With } from "../api/generated";
import type { Input, Operation } from "../store/server";

const EITHER =
  "Keep mine to make your change on top of the budget as it is, or keep theirs to go on without it.";
const TWICE = {
  why: "changed",
  short: "Changed twice",
  message: "The same thing was changed twice.",
};
const NOT_THERE = {
  why: "only_here",
  short: "Not in the budget",
  message: "The budget does not have this change.",
};

/** Seconds at 09:12 on the day of the sample, and how long before that something was done. */
const NOW = 1_797_325_920;
const HOUR = 3600;
const when = (hours: number, text: string): Moment => ({
  at: Math.round(NOW - hours * HOUR),
  text,
});

interface Told {
  readonly conflict: number;
  readonly did: string;
  readonly when: Moment;
  readonly about: { readonly why: string; readonly short: string; readonly message: string };
  readonly next?: string;
  readonly leaves?: readonly [string, string];
  readonly theirs?: readonly Theirs[];
  readonly with?: readonly With[];
  /** Why it cannot be kept. */
  readonly cannot?: string;
}

const conflictOf = ({ about, leaves, cannot, ...one }: Told): Conflict => ({
  conflict: one.conflict,
  why: about.why as Conflict["why"],
  short: about.short,
  message: about.message,
  next: one.next ?? EITHER,
  mine: {
    did: one.did,
    when: one.when,
    here: true,
    operation: "",
    input: null,
    leaves: leaves?.[0],
  },
  theirs: one.theirs ?? [],
  theirs_leaves: leaves?.[1],
  choices: cannot ? ["theirs"] : ["mine", "theirs"],
  cannot_keep: cannot,
  with: one.with ?? [],
});

const theirs = (did: string, moment: Moment, change: number, here = false): Theirs => ({
  did,
  when: moment,
  change,
  here,
});

const later = (
  conflict: number,
  did: string,
  moment: Moment,
  becomes: string,
  also_needs: readonly number[],
): With => ({
  conflict,
  did,
  when: moment,
  also_needs,
  why: null,
  // biome-ignore lint/suspicious/noThenProperty: the server calls it that, and it is a text
  then: becomes,
});

/** The conflicts of the sample, the newest first. */
const SEVEN: readonly Conflict[] = [
  conflictOf({
    conflict: 17,
    did: "Added the account Travel card, with 0.00",
    when: when(0.37, "today at 08:50"),
    about: {
      why: "refused",
      short: "Not possible now",
      message: "There is one called Travel card already.",
    },
    next: "Rename that one first. Then keep mine, or keep theirs to go on without it.",
    cannot: "It cannot be kept as the budget is now. When that changes, the choice is there again.",
    theirs: [theirs("Added the account Travel card, with 0.00", when(0.47, "today at 08:44"), 665)],
  }),
  conflictOf({
    conflict: 16,
    did: "Changed what is assigned to Groceries to 3 100.00",
    when: when(0.62, "today at 08:35"),
    about: TWICE,
    leaves: [
      "Leaves 140.00 in Groceries and 1 450.00 ready to assign.",
      "Leaves 340.00 in Groceries and 1 250.00 ready to assign.",
    ],
    theirs: [
      theirs("Moved 300.00 from Eating out to Groceries", when(0.53, "today at 08:40"), 666),
      theirs("Assigned 100.00 to Groceries", when(0.33, "today at 08:52"), 667, true),
    ],
  }),
  conflictOf({
    conflict: 14,
    did: "Changed −84.00 for Café du coin in Eating out, it was −60.00",
    when: when(11.7, "yesterday at 21:30"),
    about: TWICE,
    leaves: [
      "Leaves 66.00 in Activities and −56.00 in Eating out.",
      "Leaves 150.00 in Activities and −120.00 in Eating out.",
    ],
    theirs: [
      theirs(
        "Changed −64.00 for Café du coin in Eating out, it was −60.00",
        when(11.1, "yesterday at 22:05"),
        660,
      ),
    ],
    with: [
      later(
        15,
        "Put −84.00 for Café du coin in Activities",
        when(11.68, "yesterday at 21:31"),
        "It is made with mine, and dropped with theirs.",
        [],
      ),
    ],
  }),
  conflictOf({
    conflict: 12,
    did: "Added −230.00 for Magasin de sport, with no category yet",
    when: when(63.15, "Sat 12 at 18:03"),
    about: NOT_THERE,
    leaves: ["Leaves 14 090.00 in Current account.", "Leaves 14 320.00 in Current account."],
    with: [
      later(
        13,
        "Put −230.00 for Magasin de sport in Sports",
        when(63.1, "Sat 12 at 18:05"),
        "It also needs “Added the category Sports in Everyday”. It is made once you keep mine in both, and dropped once you keep theirs in one of them.",
        [11],
      ),
    ],
  }),
  conflictOf({
    conflict: 11,
    did: "Added the category Sports in Everyday",
    when: when(63.17, "Sat 12 at 18:02"),
    about: NOT_THERE,
    with: [
      later(
        13,
        "Put −230.00 for Magasin de sport in Sports",
        when(63.1, "Sat 12 at 18:05"),
        "It also needs “Added −230.00 for Magasin de sport, with no category yet”. It is made once you keep mine in both, and dropped once you keep theirs in one of them.",
        [12],
      ),
    ],
  }),
  conflictOf({
    conflict: 9,
    did: "Put −38.00 for Boulangerie in Eating out",
    when: when(97, "Fri 11 at 08:10"),
    about: {
      why: "unreadable",
      short: "Cannot be kept",
      message: "What this change was about cannot be found any more.",
    },
    next: "If you still want it, make it again yourself. Then keep theirs to take it off this list.",
    cannot: "It cannot be kept.",
  }),
  conflictOf({
    conflict: 8,
    did: "Added −45.00 for Librairie in Books",
    when: when(116.5, "Thu 10 at 12:40"),
    about: NOT_THERE,
    leaves: ["Leaves −10.00 in Books.", "Leaves 35.00 in Books."],
  }),
];
/** The ones that a sample with fewer of them has. */
const FIRST = [14, 16, 17, 8, 11, 12, 9];

/** What keeping mine writes, the ones that go with it included. */
export const WRITES: Readonly<Record<number, readonly (readonly [Operation, Input])[]>> = {
  16: [["assign", { category: 16, amount: 3100 }]],
  14: [
    ["edit_transaction", { transaction: 502, amount: 84 }],
    ["edit_transaction", { transaction: 502, category: 22 }],
  ],
  12: [["add_transaction", { amount: 230, title: "Magasin de sport", account: 3, category: null }]],
  11: [["manage_setup", { action: "add", what: "category", name: "Sports", group: 15 }]],
  8: [["add_transaction", { amount: 45, title: "Librairie", account: 3, category: 51 }]],
};

/** One of a long list. */
const another = (at: number): Conflict =>
  conflictOf({
    conflict: 100_000 - at,
    did: `Added −${at + 1}.00 for Boulangerie in Groceries`,
    when: when(120 + at, "Wed 9 at 08:15"),
    about: NOT_THERE,
  });

/** As many as are asked for: the seven of the sample first, then the same again and again. */
export function conflictsOf(count: number): readonly Conflict[] {
  const chosen = new Set(FIRST.slice(0, count));
  const more = Array.from({ length: Math.max(0, count - SEVEN.length) }, (_, at) => another(at));
  return [...SEVEN.filter(({ conflict }) => chosen.has(conflict)), ...more];
}

export const NO_SUCH_CONFLICT: Problem = {
  code: "not_found",
  message: "There is no such conflict any more.",
  next: "Look at the list again.",
};
