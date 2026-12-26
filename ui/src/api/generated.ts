// Made by `npm run types` from docs/openapi.json. Do not edit it.

export type AccountKind = "cash" | "current" | "savings" | "loan";

/** What a person did with an account, and what is in it. */
export interface AccountView {
  readonly balance: Amount;
  readonly closed: boolean;
  readonly id: number;
  readonly kind: AccountKind;
  /** What kind of loan it is, when it is one. */
  readonly loan?: LoanKind | null;
  readonly name: string;
  /** Whether its money is in the budget. */
  readonly on_budget: boolean;
  readonly reconciled?: Date | null;
  /** "Last reconciled 3 Dec", or that it never was. */
  readonly reconciled_text: string;
  /** Its balance is not the one it was last matched at, a week ago or more. */
  readonly to_reconcile: boolean;
}

export type Action = "add" | "rename" | "move" | "hide" | "show" | "recolour" | "close" | "reopen" | "delete" | "merge";

export interface AddConnectionInput {
  /** What to call it: "Spreadsheet script". */
  readonly name: string;
}

export interface AddDeviceInput {
  /** What to call it: "Laptop". */
  readonly name: string;
  /** The SHA-256 of its token, in hexadecimal digits. The token itself goes into the file for the device and nowhere else, so the server is not told it. */
  readonly token_hash: string;
}

export interface AddTransactionInput {
  /** The account it went through. It can be left out when there is only one. */
  readonly account?: Named | null;
  /** Always above zero: `direction` says which way it went. A sum is fine: "120+35.50". */
  readonly amount: AmountInput;
  /** Left out: the category this title had last, or Ready to assign for money that came in. Null: none yet, and it waits on Home. */
  readonly category?: Named | null;
  /** Today when left out. */
  readonly date?: Date | null;
  /** Spent when left out. */
  readonly direction?: Direction;
  /** Several categories in place of one. The parts add up to the amount. */
  readonly splits?: readonly SplitInput[];
  /** What it was, in a few words: the shop, what was bought, anything. */
  readonly title?: string;
}

export interface AdminLog {
  /** The newest first. */
  readonly entries: readonly LogEntry[];
}

/** An amount in a result: exact, and as a person reads it. */
export interface Amount {
  /** In thousandths of a unit: 120000 is 120.00. */
  readonly milli: number;
  /** Written in the format of the settings. */
  readonly text: string;
}

/** An amount as it is given: a number, or a text that may be a sum. */
export type AmountInput = number | string;

/** What History can be filtered by. */
export type Area = "transactions" | "budget" | "accounts";

export interface AssignInput {
  /** An amount to add to what is assigned now. Below zero, it takes away. */
  readonly add?: AmountInput | null;
  /** The amount to have assigned in the month, in place of what is assigned now. */
  readonly amount?: AmountInput | null;
  /** The category, by name or number. Leave it out only with `like`, for the whole month. */
  readonly category?: Named | null;
  /** Copies last month's amounts, or clears them. */
  readonly like?: Like | null;
  /** This month when left out. A later month sets money aside ahead. */
  readonly month?: Month | null;
}

export interface Backup {
  readonly bytes: number;
  readonly date: Date;
  /** The name of the file. */
  readonly name: string;
}

export interface Backups {
  /** The newest first. */
  readonly files: readonly Backup[];
  readonly folder: string;
  /** How many are kept. */
  readonly kept: number;
}

/** Something a name may have meant. */
export interface Candidate {
  readonly id: number;
  readonly name: string;
  /** Where it is, when names repeat: a category's group. */
  readonly within?: string | null;
}

export interface CategoryDetail {
  readonly category: CategoryView;
  /** For an overspent category, the ones with most money available, to cover it from. */
  readonly cover_from: readonly CategoryView[];
  /** The months in which something was assigned or happened, newest first, a year at most. */
  readonly history: readonly PastMonth[];
  /** For an overspent category, where the money comes from when nobody covers it. */
  readonly if_left?: string | null;
  readonly month: Month;
  readonly note: string;
  /** What it takes to cover it, above zero. Zero when it is not overspent. */
  readonly overspent: Amount;
  /** "420.00 spent of 300.00": of what was left from the month before and what was assigned. */
  readonly spent_text: string;
  /** Its transactions of the month, newest first. Left out where they are not at hand. */
  readonly transactions?: readonly TransactionView[] | null;
}

/** A category in a month. */
export interface CategoryView {
  /** What was spent, below zero, and what came back. */
  readonly activity: Amount;
  readonly assigned: Amount;
  readonly available: Amount;
  /** Left from the month before. */
  readonly carried: Amount;
  readonly colour: string;
  readonly group: Reference;
  readonly hidden: boolean;
  readonly id: number;
  readonly name: string;
  readonly pinned: boolean;
  readonly target?: TargetView | null;
  /** What Fund targets would give it. */
  readonly to_fund: Amount;
}

export interface ChangeDetail {
  readonly change: ChangeView;
  /** What can be done about those. */
  readonly choices: readonly ChoiceView[];
  /** The later changes that depend on it, newest first. */
  readonly depends: readonly LaterChange[];
  /** What it set on each record, 50 at most. */
  readonly details: readonly Detail[];
  /** What it did to the figures when it was made. */
  readonly effect?: Effect | null;
  /** "Ready to assign stayed at 1 250.00." Nothing when it changed. */
  readonly stayed?: string | null;
  /** What undoing it does, or redoing it when it is undone, in a sentence. */
  readonly taking_back: string;
  /** The start of its sentence: "Moved 300.00". */
  readonly title: string;
  /** The rest of it, and when: "From Eating out to Groceries. Today at 08:40." */
  readonly words: string;
}

export interface ChangeList {
  readonly accounts: number;
  /** How many there are of every area. */
  readonly all: number;
  readonly budget: number;
  /** Newest first. */
  readonly changes: readonly ChangeView[];
  /** Every month since the first change, newest first. */
  readonly months: readonly ChangeMonth[];
  /** The offset of the next page. Nothing on the last one. */
  readonly next?: number | null;
  readonly transactions: number;
}

/** A month that changes can be listed of. */
export interface ChangeMonth {
  readonly month: Month;
  /** "December", or "December 2025" of another year. */
  readonly title: string;
}

/** A change as History shows it. */
export interface ChangeView {
  readonly area: Area;
  /** The budget made it itself, such as interest. */
  readonly automatic: boolean;
  readonly can_redo: boolean;
  readonly can_undo: boolean;
  readonly date: Date;
  /** "Today", "Yesterday" or "Sun 13 Dec". */
  readonly day: string;
  /** What it did, in a sentence. */
  readonly did: string;
  readonly id: number;
  /** The day it was made, when it was saved here on another one. */
  readonly made?: MadeOn | null;
  /** Whether what was last done with it is not on the main server yet. */
  readonly queued?: boolean;
  /** Why, when a reason was given. */
  readonly reason?: string | null;
  /** "09:12". */
  readonly time: string;
  readonly undone: boolean;
}

export type CheckBooksInput = Readonly<Record<string, never>>;

export interface Checked {
  readonly fine: boolean;
  /** What is wrong, each in a sentence. */
  readonly problems: readonly string[];
  /** "Checked today at 09:00, everything adds up". */
  readonly text: string;
  readonly when: Moment;
}

/** What to do with the later changes that depend on the one to undo. */
export type Choice = "undo_later" | "balance";

/** A way to undo a change that later ones depend on. */
export interface ChoiceView {
  readonly choice: Choice;
  /** What it would do, in a sentence. */
  readonly would: string;
}

/** What kind of refusal it is. A program reads this; a person reads the message. */
export type Code = "invalid_input" | "not_found" | "ambiguous" | "refused" | "nothing_to_do" | "differs" | "stale" | "needs_choice" | "over_limit" | "not_set_up" | "key_reused" | "unauthorized" | "busy" | "other_budget" | "other_format" | "replaced" | "disk_full" | "no_budget" | "internal";

/** A part of a month's column. */
export interface ColumnPart {
  readonly colour?: string | null;
  /** How many it stands for. */
  readonly count: number;
  /** Nothing for the part the smaller ones share. */
  readonly of?: Reference | null;
  readonly spent: Amount;
}

export interface Conflict {
  /** Why `mine` is not among the choices. */
  readonly cannot_keep?: string | null;
  readonly choices: readonly Keep[];
  /** Its number, for `settle_conflict`. */
  readonly conflict: number;
  /** What happened. */
  readonly message: string;
  readonly mine: Mine;
  /** What can be done. */
  readonly next: string;
  /** The same in a few words. */
  readonly short: string;
  /** The oldest first. Empty when nothing was done to the same thing. */
  readonly theirs: readonly Theirs[];
  /** The figures of `mine.leaves` as they are without it. */
  readonly theirs_leaves?: string | null;
  readonly why: Reason;
  readonly with: readonly With[];
}

export interface ConflictList {
  /** The newest change first. */
  readonly conflicts: readonly Conflict[];
  /** The version of the budget that this was looked at on. `settle_conflict` takes it as `based_on`. */
  readonly version: number;
}

export type ConnectAssistantInput = Readonly<Record<string, never>>;

export interface ConnectMainInput {
  /** The file that `kanz devices add` wrote on the main server: the whole path of it, on this computer. */
  readonly file: string;
  /** Put the budget of the main server in the place of another one that is here. That one is kept in `backups/`. */
  readonly replace?: boolean;
}

export interface Connected {
  readonly did: string;
  /** Where the budget is kept that was replaced. */
  readonly kept?: string | null;
  /** Where the list is kept of what waited for that budget. It is there also when the file of the budget was lost. */
  readonly kept_queue?: string | null;
  /** How many changes came into the list of conflicts with it. Only this computer had them. One that needs another of them is listed with that one, and is not counted. */
  readonly only_here: number;
  readonly sync: SyncView;
}

export interface Connection {
  readonly created: Moment;
  readonly id: number;
  /** `mcp` for an assistant, `token` for a script. */
  readonly kind: string;
  readonly last_used?: Moment | null;
  readonly name: string;
  /** When it was cut off. It cannot come back: connect it again. */
  readonly revoked?: Moment | null;
}

/** How many categories each filter of Budget shows. */
export interface Counts {
  readonly overspent: number;
  readonly underfunded: number;
  readonly with_money: number;
}

export interface CoverOverspendingInput {
  /** The overspent category. Every overspent one when left out. */
  readonly category?: Named | null;
  /** The category that pays. Ready to assign when left out. */
  readonly from?: Named | null;
  /** This month when left out. */
  readonly month?: Month | null;
}

/** A day, as 2026-12-15. */
export type Date = string;

/** How a full date is written, named by an example. */
export type DateFormat = "15 Dec 2026" | "15/12/2026" | "12/15/2026" | "2026-12-15";

export interface DeleteTransactionInput {
  /** The number of the transaction. */
  readonly transaction: number;
}

/** One field of one record that a change set. */
export interface Detail {
  readonly after?: string | null;
  readonly before?: string | null;
  /** The field: "Amount", "Name". */
  readonly field: string;
  /** The record: "Groceries", "Marché central, 15 Dec". */
  readonly what: string;
}

/** Another machine of the owner's. */
export interface Device {
  readonly created: Moment;
  readonly id: number;
  readonly last_used?: Moment | null;
  readonly name: string;
  /** When it was cut off. It cannot come back: add it again. */
  readonly revoked?: Moment | null;
}

export interface Devices {
  /** The newest first, revoked ones included. */
  readonly devices: readonly Device[];
}

/** Which way the money went. */
export type Direction = "spent" | "received";

export interface DisconnectMainInput {
  /** Do it also when changes are queued. They are made in the budget here then, and sent no more. */
  readonly even_if_queued?: boolean;
}

export interface Done {
  readonly did: string;
}

export interface EditTransactionInput {
  readonly account?: Named | null;
  /** Above zero. */
  readonly amount?: AmountInput | null;
  /** One category in place of what there is, a split included. Null leaves it without one. */
  readonly category?: Named | null;
  readonly date?: Date | null;
  readonly direction?: Direction | null;
  /** Several categories. The parts add up to the amount. */
  readonly splits?: readonly SplitInput[];
  /** An empty one takes the title away. */
  readonly title?: string | null;
  /** The number of the transaction. */
  readonly transaction: number;
}

export interface Effect {
  /** The accounts whose balance changed. */
  readonly accounts: readonly Moved[];
  /** The categories whose Available changed. */
  readonly categories: readonly Moved[];
  /** The month these figures are of. */
  readonly month: Month;
  /** What to know beside the figures. */
  readonly notes: readonly string[];
  readonly ready_to_assign: Figures;
}

export interface ExplainInput {
  readonly account?: Named | null;
  /** A category. Ready to assign when this and `account` are left out. */
  readonly category?: Named | null;
  /** This month when left out. */
  readonly month?: Month | null;
}

export interface Explained {
  readonly amount: Amount;
  /** The changes that assigned money, newest first. */
  readonly changes: readonly ChangeView[];
  readonly parts: readonly Part[];
  /** "Available in Groceries, December 2026". */
  readonly title: string;
  /** The transactions behind it in that month, newest first, 200 at most. */
  readonly transactions: readonly TransactionView[];
}

export interface ExportBudgetInput {
  /** `json` is one file. `csv` is a zip with a table for each kind of record. Without it, `json`. */
  readonly format?: ExportFormat;
}

/** How an export is written. */
export type ExportFormat = "json" | "csv";

export interface Exported {
  readonly bytes: number;
  readonly did: string;
  /** Where it is, on the computer that has the budget. */
  readonly file: string;
}

export interface Figures {
  readonly after: Amount;
  readonly before: Amount;
}

export interface FindTransactionsInput {
  /** Every account of the budget when left out. A loan has to be named. */
  readonly account?: Named | null;
  readonly category?: Named | null;
  /** From this day on. */
  readonly from?: Date | null;
  /** Any category of this group. */
  readonly group?: Named | null;
  /** How many to answer with, 50 when left out and 500 at most. */
  readonly limit?: number | null;
  readonly month?: Month | null;
  /** How many to skip, for the next page. */
  readonly offset?: number | null;
  readonly show?: Show;
  /** A part of a title, a note, a category or an account, or an amount. */
  readonly text?: string | null;
  /** Up to and with this day. */
  readonly to?: Date | null;
  /** One transaction by its number, deleted or not and in any account. Nothing else is looked at. */
  readonly transaction?: number | null;
}

/** The first account of a budget. */
export interface FirstAccount {
  /** What is in it today. */
  readonly balance?: AmountInput | null;
  /** A current account when left out. */
  readonly kind?: AccountKind | null;
  readonly name: string;
}

export interface Found {
  /** How many of them each filter would leave, whatever `show` is. */
  readonly all: number;
  /** How many there are in all. */
  readonly count: number;
  readonly deleted: number;
  /** Newest first. */
  readonly months: readonly MonthCount[];
  readonly needs_category: number;
  /** The offset of the next page. Nothing on the last one. */
  readonly next?: number | null;
  /** What they add up to. */
  readonly total: Amount;
  /** Newest first. */
  readonly transactions: readonly TransactionView[];
}

export interface FoundCategory {
  readonly available: Amount;
  readonly colour: string;
  readonly group: string;
  readonly id: number;
  readonly name: string;
}

export interface FundTargetsInput {
  /** Only these categories. Every underfunded one when left out. */
  readonly categories?: readonly Named[];
  /** This month when left out. */
  readonly month?: Month | null;
}

export type GetAdminLogInput = Readonly<Record<string, never>>;

export interface GetCategoryInput {
  readonly category: Named;
  /** This month when left out. */
  readonly month?: Month | null;
}

export interface GetChangeInput {
  /** Its number in History. */
  readonly change: number;
}

export interface GetLoanInput {
  /** What if this much more was paid each month? */
  readonly extra?: AmountInput | null;
  /** The loan, by the name or number of its account. */
  readonly loan: Named;
  /** What if this was paid each month? */
  readonly payment?: AmountInput | null;
}

export interface GetMonthInput {
  /** This month when left out. */
  readonly month?: Month | null;
}

/** The input of an operation that asks for nothing. */
export type GetOverviewInput = Readonly<Record<string, never>>;

/** The input of an operation that asks for nothing. */
export type GetSettingsInput = Readonly<Record<string, never>>;

/** The input of an operation that asks for nothing. */
export type GetSetupInput = Readonly<Record<string, never>>;

export type GetStatusInput = Readonly<Record<string, never>>;

export type GetSyncInput = Readonly<Record<string, never>>;

export interface Goals {
  /** How many need more this month. */
  readonly behind: number;
  /** The soonest due first. */
  readonly goals: readonly CategoryView[];
  /** What goals and loans ask for each month. */
  readonly monthly: Amount;
  /** What they still need this month. */
  readonly more_needed: Amount;
  /** What is owed on loans. */
  readonly owed: Amount;
  readonly owed_to_you: readonly LoanSummary[];
  readonly paying_off: readonly LoanSummary[];
  /** What all goals have together. */
  readonly saved: Amount;
  /** What they want together. */
  readonly wanted: Amount;
}

/** A group in a month, with its categories. */
export interface GroupView {
  readonly activity: Amount;
  readonly assigned: Amount;
  readonly available: Amount;
  readonly categories: readonly CategoryView[];
  readonly colour: string;
  readonly hidden: boolean;
  readonly id: number;
  readonly name: string;
}

export interface IncomeReport {
  /** What an average full month left. */
  readonly average_left?: Amount | null;
  /** Oldest first. */
  readonly months: readonly IncomeRow[];
  /** The periods of this length, from this month back to the first one of the budget. */
  readonly periods: readonly Period[];
  /** What that figure is: "left over in an average month, from July to November." Without a full month it is about the last one: "left over in December so far." */
  readonly said: string;
  /** "Jul to Dec 2026". */
  readonly title: string;
}

export interface IncomeReportInput {
  /** The last month of the report. This month when left out. */
  readonly last?: Month | null;
  /** How many months, 6 when left out and 24 at most. */
  readonly months?: number | null;
}

export interface IncomeRow {
  readonly income: Amount;
  /** Income less what was spent. Below zero when more was spent. */
  readonly left: Amount;
  readonly month: MonthName;
  readonly spent: Amount;
}

/** The two sides of a choice. */
export type Keep = "mine" | "theirs";

export interface KnownTitle {
  /** The day it was last used. */
  readonly last: Date;
  readonly title: string;
  /** The category it had last. */
  readonly usual_category?: Reference | null;
}

/** A change that stands in the way of a write or an undo. */
export interface LaterChange {
  readonly change: number;
  readonly did: string;
}

/** Assigning a month in one go. */
export type Like = "last_month" | "nothing";

/** What an app may do in one go. What is null has no limit. */
export interface LimitsView {
  /** The most money one change may move. */
  readonly amount?: Amount | null;
  readonly changes_an_hour?: number | null;
  /** The most transactions and assignments one change may touch. */
  readonly lines?: number | null;
}

export interface LineView {
  readonly amount: Amount;
  /** Nothing when it still needs a category. 0 is Ready to assign. */
  readonly category?: Reference | null;
  readonly colour?: string | null;
  readonly memo: string;
}

export interface ListChangesInput {
  /** Only changes to transactions, to the budget or to accounts. */
  readonly area?: Area | null;
  /** How many to answer with, 50 when left out and 500 at most. */
  readonly limit?: number | null;
  /** Only changes made in this month. */
  readonly month?: Month | null;
  /** How many to skip, for the next page. */
  readonly offset?: number | null;
  /** Words of the sentence. */
  readonly text?: string | null;
}

export type ListConflictsInput = Readonly<Record<string, never>>;

export type ListDevicesInput = Readonly<Record<string, never>>;

/** The input of an operation that asks for nothing. */
export type ListGoalsInput = Readonly<Record<string, never>>;

export interface ListTitlesInput {
  /** How many, 100 when left out. */
  readonly limit?: number | null;
  /** A part of a title. Every title when left out. */
  readonly text?: string | null;
}

export type LoanKind = "interest" | "flexible" | "lent";

/** How a loan ends with the same payment every month. */
export interface LoanPlan {
  /** The interest still to pay. */
  readonly interest: Amount;
  /** In words, when this payment never ends the loan. */
  readonly never?: string | null;
  readonly paid_off?: Month | null;
  readonly paid_off_text?: string | null;
  readonly payment: Amount;
  /** How many payments are left. */
  readonly payments: number;
  /** What is owed after each payment. */
  readonly points: readonly LoanPoint[];
  /** "38 payments, 5 153.48 of interest still to pay". */
  readonly text: string;
}

/** What is owed at the end of a month. */
export interface LoanPoint {
  readonly month: Month;
  readonly owed: Amount;
}

/** A loan in a list. */
export interface LoanSummary {
  readonly account: Reference;
  readonly category?: Reference | null;
  /** The colour of the group its payments are in. */
  readonly colour?: string | null;
  /** The month it ends, by its payment or its target. */
  readonly ends?: Month | null;
  readonly ends_text?: string | null;
  readonly kind: LoanKind;
  /** What a month asks for: its payment, or what its target works out. */
  readonly monthly: Amount;
  readonly more_needed: Amount;
  /** What was borrowed or lent at first. */
  readonly original: Amount;
  /** What is still owed, by you or to you. */
  readonly owed: Amount;
  /** What of it is paid. */
  readonly paid: Amount;
  /** Who it is with. */
  readonly who: string;
}

/** The terms of a loan. What is left out stays as it is. */
export interface LoanTerms {
  /** The category its payments come out of. */
  readonly category?: Named | null;
  /** With interest, without, or money you lent. */
  readonly kind?: LoanKind | null;
  /** What was borrowed at first. */
  readonly original?: AmountInput | null;
  /** What is paid each month. 0 for no set payment. */
  readonly payment?: AmountInput | null;
  /** The day of the month it is paid, from 1 to 31. */
  readonly payment_day?: number | null;
  /** The rate of a year in percent: 6.5 is 6.5%. */
  readonly rate?: AmountInput | null;
  /** Who it is owed to, or by. */
  readonly who?: string | null;
}

export interface LoanView {
  /** The category its payments come out of, this month. */
  readonly category?: CategoryView | null;
  /** What was owed at the end of each month until now. */
  readonly history: readonly LoanPoint[];
  readonly loan: LoanSummary;
  /** The payment of this month is recorded. */
  readonly paid_this_month: boolean;
  readonly payment: Amount;
  readonly payment_day?: number | null;
  /** "On the 5th, from Car loan payment". */
  readonly payment_text?: string | null;
  /** With the payment that is set. Nothing without one. */
  readonly plan?: LoanPlan | null;
  /** In basis points: 650 is 6.5%. */
  readonly rate: number;
  /** "6.5%". */
  readonly rate_text?: string | null;
  /** Payments and interest, newest first. Left out where they are not at hand. */
  readonly transactions?: readonly TransactionView[] | null;
  readonly what_if?: WhatIf | null;
}

export interface LogEntry {
  readonly did: string;
  readonly when: Moment;
}

/** When a change was made that came from another device later. */
export interface MadeOn {
  readonly date: Date;
  /** "Made yesterday" or "Made Thu 31 Dec". */
  readonly text: string;
}

/** The main server that a copy follows. */
export interface MainView {
  readonly address: string;
  /** Its version of Kanz. Nothing before it answered once. */
  readonly kanz?: string | null;
}

export type MakeBackupInput = Readonly<Record<string, never>>;

export interface ManageSetupInput {
  readonly action: Action;
  /** What is in a new account today. For a loan, what is still owed. */
  readonly balance?: AmountInput | null;
  /** The colour of a group, as #3B5BC0. */
  readonly colour?: string | null;
  /** The group of a category. */
  readonly group?: Named | null;
  /** Where the content of a deleted or merged one goes. */
  readonly into?: Named | null;
  /** The kind of a new account. */
  readonly kind?: AccountKind | null;
  /** The terms of a new loan. */
  readonly loan?: LoanTerms | null;
  /** The name of a new one, or the new name. */
  readonly name?: string | null;
  /** False follows a new account beside the budget. A loan always is. */
  readonly on_budget?: boolean | null;
  /** Its place among the others, from 0. */
  readonly position?: number | null;
  /** The one to change, by name or number. Not for `add`. */
  readonly target?: Named | null;
  readonly what: What;
}

/** The change that waits for a choice. */
export interface Mine {
  readonly did: string;
  /** Whether it was made on this computer. */
  readonly here: boolean;
  /** What it asks, with a number for each name. Nothing when this computer did not keep it. When `why` is `unreadable`, a number may stand for something else by now. */
  readonly input?: {  } | null;
  /** What there is left once it is kept, with those under `with` that are made at once. */
  readonly leaves?: string | null;
  readonly operation: string;
  readonly when: Moment;
}

/** A moment, as a sentence has it: "today at 09:12", "yesterday at 19:30", "2 Dec at 08:00". */
export interface Moment {
  /** Seconds since 1970. */
  readonly at: number;
  readonly text: string;
}

/** A month, as 2026-12. */
export type Month = string;

/** How many of the transactions found are in a month. */
export interface MonthCount {
  readonly count: number;
  readonly month: Month;
  /** "December", and with its year when that is another one. */
  readonly name: string;
  /** "December 2026". */
  readonly title: string;
}

/** A month on the axis of a report. */
export interface MonthName {
  readonly month: Month;
  /** "December". */
  readonly name: string;
  /** It is not over yet. */
  readonly running: boolean;
  /** "Dec". */
  readonly short: string;
}

export interface MonthView {
  readonly assigned: Amount;
  readonly counts: Counts;
  readonly groups: readonly GroupView[];
  readonly month: Month;
  readonly note: string;
  /** What overspent categories are below zero by, together. */
  readonly overspent: Amount;
  readonly ready_to_assign: ReadyView;
  /** What was spent, above zero. */
  readonly spent: Amount;
  readonly strip: readonly StripPart[];
  /** "December 2026". */
  readonly title: string;
  /** What Fund targets would give, if Ready to assign has it. */
  readonly to_fund: Amount;
}

export interface MoveMoneyInput {
  readonly amount: AmountInput;
  /** The category that gives, or "Ready to assign". */
  readonly from: Named;
  /** This month when left out. */
  readonly month?: Month | null;
  /** The category that gets it, or "Ready to assign". */
  readonly to: Named;
}

/** A category's Available or an account's balance that changed. */
export interface Moved {
  readonly after: Amount;
  readonly before: Amount;
  readonly id: number;
  readonly name: string;
}

/** A record, by its number or its name. */
export type Named = number | string;

export interface NewConnection {
  readonly id: number;
  readonly name: string;
  /** Shown this once: Kanz keeps only its hash. */
  readonly token: string;
}

export interface NewDevice {
  /** Its number. */
  readonly device: number;
  readonly did: string;
}

/** The operation that takes a change back, or puts it back. */
export interface NextStep {
  readonly change: number;
  /** `undo` or `redo`. */
  readonly operation: string;
}

/** How numbers are written, named by an example. */
export type NumberFormat = "1 234.56" | "1 234,56" | "1,234.56" | "1.234,56";

export type OpenBackupsInput = Readonly<Record<string, never>>;

export interface Overview {
  readonly accounts: readonly AccountView[];
  readonly assigned: Amount;
  /** What the accounts of the budget hold together. */
  readonly in_accounts: Amount;
  readonly month: Month;
  /** The categories pinned to Home. */
  readonly pinned: readonly CategoryView[];
  readonly ready_to_assign: Amount;
  readonly spent: Amount;
  /** "Tuesday 15 December". */
  readonly title: string;
  readonly to_do: ToDo;
}

/** One part of a figure. The parts add up to it. */
export interface Part {
  readonly amount: Amount;
  readonly text: string;
}

/** What happened to a category in a month. */
export interface PastMonth {
  readonly activity: Amount;
  readonly assigned: Amount;
  readonly available: Amount;
  readonly month: Month;
  /** "December". */
  readonly name: string;
}

/** Months that a report can be asked for. */
export interface Period {
  readonly last: Month;
  /** "Jul to Dec 2026". */
  readonly title: string;
}

export interface PinCategoryInput {
  readonly category: Named;
  /** False takes it off Home. */
  readonly pinned?: boolean;
}

export interface Problem {
  /** What a name may have meant. */
  readonly candidates?: readonly Candidate[];
  /** The changes that stand in the way. */
  readonly changes?: readonly LaterChange[];
  readonly code: Code;
  /** What is wrong, in a sentence for a person. */
  readonly message: string;
  /** What to do about it. */
  readonly next?: string | null;
}

/** Ready to assign and the parts it is made of. */
export interface ReadyView {
  readonly amount: Amount;
  /** What is assigned this month. */
  readonly assigned: Amount;
  /** Left from the months before. */
  readonly from_before: Amount;
  /** Assigned in later months, beyond their own income. */
  readonly held_for_later: Amount;
  /** What came in this month. */
  readonly income: Amount;
  /** Overspent the month before. */
  readonly overspent_before: Amount;
}

/** Why a change waits for somebody to choose. */
export type Reason = "changed" | "refused" | "only_here" | "unreadable";

export interface ReconcileInput {
  readonly account: Named;
  /** Adds what is missing or too much as an adjustment, when the balance differs. */
  readonly adjust?: boolean;
  /** What is really in the account. */
  readonly balance: AmountInput;
}

export interface RecordLoanPaymentInput {
  /** The budget account it is paid from, or paid back into for money you lent. The one used last when left out. */
  readonly account?: Named | null;
  /** The loan's payment when left out, or what is still owed when that is less. */
  readonly amount?: AmountInput | null;
  /** Today when left out. */
  readonly date?: Date | null;
  /** The loan, by the name or number of its account. */
  readonly loan: Named;
  readonly title?: string;
}

export interface RedoInput {
  /** Its number in History. The last one undone when left out. */
  readonly change?: number | null;
}

/** A record by its number and name. */
export interface Reference {
  readonly id: number;
  readonly name: string;
}

export interface RestoreTransactionInput {
  /** The number of the transaction. */
  readonly transaction: number;
}

export interface RevokeConnectionInput {
  /** Its number. */
  readonly connection: number;
}

export interface RevokeDeviceInput {
  /** Its number. */
  readonly device: number;
}

/** What this machine is to the budget. */
export type Role = "main" | "copy";

export interface SearchInput {
  /** How many of each kind, 8 when left out. */
  readonly limit?: number | null;
  /** What to look for: a part of a name. */
  readonly text: string;
}

export interface SearchResults {
  readonly accounts: readonly AccountView[];
  readonly categories: readonly FoundCategory[];
}

/** The change that is on its way. */
export interface Sending {
  readonly number: number;
  readonly of: number;
}

export interface SetCategoryInput {
  readonly category: Named;
  /** The numbers of the transactions. */
  readonly transactions: readonly number[];
}

export interface SetGoalInput {
  /** The amount to have by the date, or to assign every month. A loan needs none. */
  readonly amount?: AmountInput | null;
  /** The month it is due. */
  readonly by?: Month | null;
  /** The category, by name or number. With `group`, the name of a new one. */
  readonly category: Named;
  /** Makes the category in this group, with the goal. */
  readonly group?: Named | null;
  /** The kind of target. When left out it is kept, or it is `by_date` when `by` is given and `monthly` when it is not. */
  readonly kind?: TargetKind | null;
  /** The loan it pays, for `pay_off` and `payment`. */
  readonly loan?: Named | null;
  /** Pauses it, or resumes it. */
  readonly paused?: boolean | null;
  /** Removes the target. The money stays in the category. */
  readonly remove?: boolean;
  /** Starts again every year after its month. */
  readonly yearly?: boolean | null;
}

/** The terms of a loan. What is left out stays as it is. */
export interface SetLoanInput {
  /** The category its payments come out of. */
  readonly category?: Named | null;
  /** With interest, without, or money you lent. */
  readonly kind?: LoanKind | null;
  /** The loan, by the name or number of its account. */
  readonly loan: Named;
  /** What was borrowed at first. */
  readonly original?: AmountInput | null;
  /** What is paid each month. 0 for no set payment. */
  readonly payment?: AmountInput | null;
  /** The day of the month it is paid, from 1 to 31. */
  readonly payment_day?: number | null;
  /** The rate of a year in percent: 6.5 is 6.5%. */
  readonly rate?: AmountInput | null;
  /** Who it is owed to, or by. */
  readonly who?: string | null;
}

export interface SetNoteInput {
  /** The category the note is about. A month when left out. */
  readonly category?: Named | null;
  /** The month the note is about. This month when both are left out. */
  readonly month?: Month | null;
  /** The whole note. An empty text removes it. */
  readonly text: string;
}

export interface SettingsView {
  /** The three letters of the currency. */
  readonly currency: string;
  readonly dates: DateFormat;
  readonly numbers: NumberFormat;
  /** False before the budget was started. The rest is what it would start with. */
  readonly started: boolean;
  readonly today: Date;
  readonly week_starts: Weekday;
}

export interface SettleConflictInput {
  /** The `version` of the list. `mine` is refused when something was done since that is not in it. */
  readonly based_on?: number | null;
  /** The number of the conflict, or of a change that was left out before. */
  readonly conflict: number;
  readonly keep: Keep;
}

/** What came of a choice. */
export interface Settled {
  /** The changes that were made of it, in their order. `undo` takes them. */
  readonly changes: readonly number[];
  /** How many conflicts are left. */
  readonly conflicts: number;
  readonly did: string;
  /** Whether some of it still waits for the main server. */
  readonly queued: boolean;
}

export interface Setup {
  readonly accounts: readonly AccountView[];
  readonly groups: readonly SetupGroup[];
  /** Everything in the accounts, less what is owed. */
  readonly net_worth: Amount;
}

export interface SetupCategory {
  readonly hidden: boolean;
  readonly id: number;
  readonly name: string;
  readonly note: string;
  readonly pinned: boolean;
  /** Its target in words. Nothing without one. */
  readonly target?: string | null;
  /** How many transactions it has. */
  readonly uses: number;
}

export interface SetupGroup {
  readonly categories: readonly SetupCategory[];
  readonly colour: string;
  readonly hidden: boolean;
  readonly id: number;
  readonly name: string;
}

/** Which transactions a list keeps. */
export type Show = "all" | "needs_category" | "deleted";

export interface SpendingReport {
  readonly category?: Reference | null;
  /** Each month cut in parts by the last one: the same groups in every column. */
  readonly columns: readonly (readonly ColumnPart[])[];
  /** Nothing for all spending. */
  readonly group?: Reference | null;
  readonly months: readonly MonthName[];
  /** The periods of this length, from this month back to the first one of the budget. */
  readonly periods: readonly Period[];
  /** Its groups or its categories. The most spent in the last month first. */
  readonly rows: readonly SpendingRow[];
  /** What the figure of each month is: "Spent in Everyday in December so far." */
  readonly said: readonly string[];
  /** "Jul to Dec 2026". */
  readonly title: string;
  /** Everything in the report, month by month. */
  readonly total: SpendingRow;
}

export interface SpendingReportInput {
  /** This category alone. */
  readonly category?: Named | null;
  /** The categories of this group. Every group when this and `category` are left out. */
  readonly group?: Named | null;
  /** The last month of the report. This month when left out. */
  readonly last?: Month | null;
  /** How many months, 6 when left out and 24 at most. */
  readonly months?: number | null;
}

/** A group or a category over the months of a report. */
export interface SpendingRow {
  /** The average of the full months. */
  readonly average?: Amount | null;
  readonly colour: string;
  readonly id: number;
  /** What was spent in each month. Below zero when more came back. */
  readonly months: readonly Amount[];
  readonly name: string;
}

/** One part of a split. */
export interface SplitInput {
  /** Above zero, in the direction of the transaction. Below zero for a part that goes the other way, such as a deposit given back. */
  readonly amount: AmountInput;
  /** Nothing leaves this part without a category for now. */
  readonly category?: Named | null;
  readonly memo?: string;
}

export interface StartBudgetInput {
  readonly account?: FirstAccount | null;
  /** The three letters of the currency, such as MAD. */
  readonly currency: string;
  readonly dates?: DateFormat | null;
  readonly numbers?: NumberFormat | null;
  readonly week_starts?: Weekday | null;
}

export interface Status {
  /** For the assistant on this computer. It has none, unless `kanz.toml` sets some. */
  readonly assistant_limits: LimitsView;
  readonly backups: Backups;
  readonly bytes: number;
  /** How many times the budget changed. */
  readonly changes: number;
  /** The last check of the books. A backup is checked each day. */
  readonly checked?: Checked | null;
  /** The newest first, revoked ones included. */
  readonly connections: readonly Connection[];
  /** What became of the file when it is damaged or gone and comes again from the main server, and where a whole one is kept. Nothing while all is well. */
  readonly damage?: string | null;
  readonly file: string;
  /** Of the file's tables. 0 while there is no budget, or it cannot be read. */
  readonly file_version: number;
  /** The latest change, in a sentence. */
  readonly last_change?: string | null;
  /** For the connected apps that are scripts. */
  readonly limits: LimitsView;
  /** Why nothing can be asked of the budget, and what to do: it has still to come to this computer, or another file took its place. Nothing while all is well. */
  readonly no_budget?: WhyNoBudget | null;
  /** Of Kanz. */
  readonly version: string;
}

/** One part of the month's strip. */
export interface StripPart {
  readonly assigned: Amount;
  readonly colour?: string | null;
  /** Nothing for the part the smaller groups share. */
  readonly group?: Reference | null;
  /** How many groups it stands for. */
  readonly groups: number;
  readonly spent: Amount;
}

export type SyncNowInput = Readonly<Record<string, never>>;

export type SyncReason = "revoked" | "other_budget" | "other_format" | "replaced" | "two_main_servers" | "old_main_server_refuses" | "disk_full" | "damaged" | "unable";

export type SyncState = "connected" | "syncing" | "offline" | "needs_attention";

/** Where the budget here comes from, and how far it is. */
export interface SyncView {
  /** How many choices there are to make. */
  readonly conflicts: number;
  /** Nothing on a main server. */
  readonly main?: MainView | null;
  /** What to do, when there is something to do. On a copy also what became of a budget file here that is damaged or gone, and where a whole one is kept. */
  readonly next?: string | null;
  /** How many changes are not on the main server yet. */
  readonly queued: number;
  /** Why a person has to do something. A main server has one when another machine took its place, or is one too or may be. */
  readonly reason?: SyncReason | null;
  readonly role: Role;
  readonly sending?: Sending | null;
  /** Nothing on a main server. */
  readonly state?: SyncState | null;
  /** Nothing on a main server, and before the first time. */
  readonly synced?: Synced | null;
  /** The state in a sentence. */
  readonly text: string;
}

/** When a copy last had everything the main server had. */
export interface Synced {
  /** The version of the budget here. */
  readonly version: number;
  readonly when: Moment;
}

export type TargetKind = "monthly" | "refill" | "by_date" | "pay_off" | "payment";

export type TargetState = "on_track" | "behind" | "reached" | "paused";

/** The target of a category in a month. */
export interface TargetView {
  /** The amount to have, or to assign each month. For a loan, what is owed. */
  readonly amount: Amount;
  /** The month it ends if every month gets what this one got. */
  readonly at_this_pace?: Month | null;
  readonly at_this_pace_text?: string | null;
  /** The month it is due, the next time for a yearly one. */
  readonly due?: Month | null;
  readonly due_text?: string | null;
  readonly kind: TargetKind;
  readonly loan?: Reference | null;
  /** What this month asks for. */
  readonly monthly: Amount;
  /** What is still to assign this month. */
  readonly more_needed: Amount;
  /** For a target with an end, how it gets there: "600.00 a month gets you there by Nov 2027. At this month’s 400.00, you get there by May 2028." */
  readonly outlook?: string | null;
  /** The month it was set. */
  readonly since: Month;
  readonly state: TargetState;
  /** In words: "3 300.00 every month", "9 200.00 by Nov 2027". */
  readonly text: string;
  /** What is still to save. Nothing when the target has no end. */
  readonly to_go?: Amount | null;
  readonly yearly: boolean;
}

/** Something that was done since to what the change is about. The budget has it. */
export interface Theirs {
  /** Its number in History. Nothing while it waits for the main server and has none. */
  readonly change?: number | null;
  readonly did: string;
  /** Whether it was made on this computer. */
  readonly here: boolean;
  readonly when: Moment;
}

export interface Titles {
  /** The one that is the text itself, then the last used first. */
  readonly titles: readonly KnownTitle[];
}

/** What waits for a person. */
export interface ToDo {
  /** How many changes of this computer are in no budget and wait for a choice. `list_conflicts` has them. */
  readonly conflicts: number;
  readonly count: number;
  /** Newest first. */
  readonly needs_category: readonly TransactionView[];
  readonly overspent: readonly CategoryView[];
  readonly reconcile: readonly AccountView[];
  /** What needs most first. */
  readonly underfunded: readonly CategoryView[];
}

export type TransactionKind = "normal" | "opening" | "adjustment" | "interest";

export interface TransactionView {
  readonly account: Reference;
  /** Below zero when money left the account. */
  readonly amount: Amount;
  /** What the account held after it, in a list of one account. */
  readonly balance?: Amount | null;
  readonly date: Date;
  /** "Tue 8 Dec". */
  readonly date_text: string;
  /** "Tue 8", for a list where a heading names the month. */
  readonly day_text: string;
  /** The day it was deleted. It can be restored for 30 days. */
  readonly deleted?: Date | null;
  readonly id: number;
  readonly kind: TransactionKind;
  /** Where it counts: one line, or several when it is split. */
  readonly lines: readonly LineView[];
  readonly needs_category: boolean;
  /** The transaction on the other side of a transfer. */
  readonly other_side?: number | null;
  /** What was typed, or what stands for it: "To Savings", "Interest", "Payment from Savings". */
  readonly title: string;
  /** The account on the other side of a transfer. */
  readonly transfer?: Reference | null;
  /** Nothing was typed. */
  readonly untitled: boolean;
}

export interface TransferInput {
  readonly amount: AmountInput;
  /** The category the money comes out of, when it goes to an account beside the budget. A loan has its own. */
  readonly category?: Named | null;
  /** Today when left out. */
  readonly date?: Date | null;
  /** The account the money leaves. */
  readonly from: Named;
  /** What it was for, in a few words. */
  readonly title?: string;
  /** The account it goes to. */
  readonly to: Named;
}

export interface UndoInput {
  /** Its number in History. The latest change when left out. */
  readonly change?: number | null;
  /** Only when later changes depend on it. */
  readonly choice?: Choice | null;
}

export interface UpdateSettingsInput {
  /** The three letters of the currency, such as MAD. */
  readonly currency?: string | null;
  readonly dates?: DateFormat | null;
  readonly numbers?: NumberFormat | null;
  readonly week_starts?: Weekday | null;
}

export type Weekday = "monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday" | "sunday";

/** What an action is about. */
export type What = "account" | "group" | "category";

/** A plan with another payment, against the one there is. */
export interface WhatIf {
  /** "Paid off Mar 2029, 11 months sooner". */
  readonly headline: string;
  readonly less_interest?: Amount | null;
  /** How many months sooner it ends. */
  readonly months_sooner?: number | null;
  readonly plan: LoanPlan;
  /** "1 417.95 less interest, at 1 950.00 a month". */
  readonly text: string;
}

/** The refusal that whoever needs the budget gets now. */
export interface WhyNoBudget {
  readonly message: string;
  readonly next?: string | null;
}

/** A later change that waits for the choice. */
export interface With {
  /** The other conflicts in the list that it waits for. */
  readonly also_needs: readonly number[];
  readonly conflict: number;
  readonly did: string;
  /** What becomes of it after each choice. */
  readonly then: string;
  readonly when: Moment;
  /** Its own reason to wait, so that it stays in the list when the other one is kept. */
  readonly why?: Reason | null;
}

/** What a write did to the balances. */
export interface WriteEffect {
  /** The accounts whose balance changed. */
  readonly accounts: readonly WriteMoved[];
  /** The categories whose Available changed. */
  readonly categories: readonly WriteMoved[];
  /** The month these figures are of. */
  readonly month: Month;
  /** What to know beside the figures. */
  readonly notes: readonly string[];
  readonly ready_to_assign: Figures;
}

/** A category's Available or an account's balance that changed. */
export interface WriteMoved {
  readonly after: Amount;
  readonly before: Amount;
  /** Nothing for one that a queued change adds and that is in no budget here yet. */
  readonly id?: number | null;
  readonly name: string;
}

export interface WriteResult {
  /** The number of the change in History. Nothing for a dry run, and for a queued one that is in no budget here yet. */
  readonly change?: number | null;
  /** What it did, in a sentence. History says the same. */
  readonly did: string;
  readonly dry_run: boolean;
  readonly effect: WriteEffect;
  /** What is left where it gave and where it took, in a sentence. */
  readonly leaves?: string | null;
  /** What it did to each record, when it was asked for. */
  readonly patch?: readonly unknown[] | null;
  /** Whether it is kept here and goes to the main server later, by itself. It is in the budget here already, with numbers that become other ones then. When it has no number in `change`, it could not be made here yet, and its figures are not in the budget. */
  readonly queued?: boolean;
  /** The record it made or changed. */
  readonly record?: number | null;
  /** How to take it back. Nothing for a dry run, or when interest is put back. */
  readonly undo?: NextStep | null;
  /** The version of the budget after it. */
  readonly version: number;
}

/** Every read: what it is asked and what it answers. */
export interface Reads {
  explain: { input: ExplainInput; result: Explained };
  find_transactions: { input: FindTransactionsInput; result: Found };
  get_category: { input: GetCategoryInput; result: CategoryDetail };
  get_change: { input: GetChangeInput; result: ChangeDetail };
  get_loan: { input: GetLoanInput; result: LoanView };
  get_month: { input: GetMonthInput; result: MonthView };
  get_overview: { input: GetOverviewInput; result: Overview };
  get_settings: { input: GetSettingsInput; result: SettingsView };
  get_setup: { input: GetSetupInput; result: Setup };
  income_report: { input: IncomeReportInput; result: IncomeReport };
  list_changes: { input: ListChangesInput; result: ChangeList };
  list_goals: { input: ListGoalsInput; result: Goals };
  list_titles: { input: ListTitlesInput; result: Titles };
  search: { input: SearchInput; result: SearchResults };
  spending_report: { input: SpendingReportInput; result: SpendingReport };
}

/** Every write and what it is asked. All of them answer with a `WriteResult`. */
export interface Writes {
  add_transaction: AddTransactionInput;
  assign: AssignInput;
  cover_overspending: CoverOverspendingInput;
  delete_transaction: DeleteTransactionInput;
  edit_transaction: EditTransactionInput;
  fund_targets: FundTargetsInput;
  manage_setup: ManageSetupInput;
  move_money: MoveMoneyInput;
  pin_category: PinCategoryInput;
  reconcile: ReconcileInput;
  record_loan_payment: RecordLoanPaymentInput;
  redo: RedoInput;
  restore_transaction: RestoreTransactionInput;
  set_category: SetCategoryInput;
  set_goal: SetGoalInput;
  set_loan: SetLoanInput;
  set_note: SetNoteInput;
  start_budget: StartBudgetInput;
  transfer: TransferInput;
  undo: UndoInput;
  update_settings: UpdateSettingsInput;
}

/** What is about the file and the connected apps. None of it is in History. */
export interface Admin {
  add_connection: { input: AddConnectionInput; result: NewConnection };
  add_device: { input: AddDeviceInput; result: NewDevice };
  check_books: { input: CheckBooksInput; result: Checked };
  connect_assistant: { input: ConnectAssistantInput; result: Done };
  export_budget: { input: ExportBudgetInput; result: Exported };
  get_admin_log: { input: GetAdminLogInput; result: AdminLog };
  get_status: { input: GetStatusInput; result: Status };
  list_devices: { input: ListDevicesInput; result: Devices };
  make_backup: { input: MakeBackupInput; result: Backups };
  open_backups: { input: OpenBackupsInput; result: Done };
  revoke_connection: { input: RevokeConnectionInput; result: Done };
  revoke_device: { input: RevokeDeviceInput; result: Done };
}

/** What is about the main server that this machine follows. None of it is in History. */
export interface Syncs {
  connect_main: { input: ConnectMainInput; result: Connected };
  disconnect_main: { input: DisconnectMainInput; result: Connected };
  get_sync: { input: GetSyncInput; result: SyncView };
  list_conflicts: { input: ListConflictsInput; result: ConflictList };
  settle_conflict: { input: SettleConflictInput; result: Settled };
  sync_now: { input: SyncNowInput; result: SyncView };
}

/** Where each operation is. A part in braces is a field of its input. */
export const ROUTES: Readonly<
  Record<
    keyof Reads | keyof Writes | keyof Admin | keyof Syncs,
    { readonly method: string; readonly path: string }
  >
> = {
  add_connection: { method: "POST", path: "/v1/admin/connections" },
  add_device: { method: "POST", path: "/v1/admin/devices" },
  add_transaction: { method: "POST", path: "/v1/transactions" },
  assign: { method: "POST", path: "/v1/assign" },
  check_books: { method: "POST", path: "/v1/admin/check" },
  connect_assistant: { method: "POST", path: "/v1/admin/assistant" },
  connect_main: { method: "PUT", path: "/v1/sync/main" },
  cover_overspending: { method: "POST", path: "/v1/months/{month}/cover-overspending" },
  delete_transaction: { method: "DELETE", path: "/v1/transactions/{transaction}" },
  disconnect_main: { method: "DELETE", path: "/v1/sync/main" },
  edit_transaction: { method: "PATCH", path: "/v1/transactions/{transaction}" },
  explain: { method: "GET", path: "/v1/explain" },
  export_budget: { method: "POST", path: "/v1/admin/export" },
  find_transactions: { method: "GET", path: "/v1/transactions" },
  fund_targets: { method: "POST", path: "/v1/months/{month}/fund-targets" },
  get_admin_log: { method: "GET", path: "/v1/admin/log" },
  get_category: { method: "GET", path: "/v1/categories/{category}" },
  get_change: { method: "GET", path: "/v1/changes/{change}" },
  get_loan: { method: "GET", path: "/v1/loans/{loan}" },
  get_month: { method: "GET", path: "/v1/months/{month}" },
  get_overview: { method: "GET", path: "/v1/overview" },
  get_settings: { method: "GET", path: "/v1/settings" },
  get_setup: { method: "GET", path: "/v1/setup" },
  get_status: { method: "GET", path: "/v1/admin/status" },
  get_sync: { method: "GET", path: "/v1/sync" },
  income_report: { method: "GET", path: "/v1/reports/income" },
  list_changes: { method: "GET", path: "/v1/changes" },
  list_conflicts: { method: "GET", path: "/v1/sync/conflicts" },
  list_devices: { method: "GET", path: "/v1/admin/devices" },
  list_goals: { method: "GET", path: "/v1/goals" },
  list_titles: { method: "GET", path: "/v1/titles" },
  make_backup: { method: "POST", path: "/v1/admin/backups" },
  manage_setup: { method: "POST", path: "/v1/setup" },
  move_money: { method: "POST", path: "/v1/move-money" },
  open_backups: { method: "POST", path: "/v1/admin/backups/open" },
  pin_category: { method: "PUT", path: "/v1/categories/{category}/pin" },
  reconcile: { method: "POST", path: "/v1/accounts/{account}/reconcile" },
  record_loan_payment: { method: "POST", path: "/v1/loans/{loan}/payments" },
  redo: { method: "POST", path: "/v1/redo" },
  restore_transaction: { method: "POST", path: "/v1/transactions/{transaction}/restore" },
  revoke_connection: { method: "DELETE", path: "/v1/admin/connections/{connection}" },
  revoke_device: { method: "DELETE", path: "/v1/admin/devices/{device}" },
  search: { method: "GET", path: "/v1/search" },
  set_category: { method: "POST", path: "/v1/transactions/category" },
  set_goal: { method: "PUT", path: "/v1/categories/{category}/goal" },
  set_loan: { method: "PATCH", path: "/v1/loans/{loan}" },
  set_note: { method: "PUT", path: "/v1/note" },
  settle_conflict: { method: "POST", path: "/v1/sync/conflicts/{conflict}" },
  spending_report: { method: "GET", path: "/v1/reports/spending" },
  start_budget: { method: "POST", path: "/v1/start" },
  sync_now: { method: "POST", path: "/v1/sync/now" },
  transfer: { method: "POST", path: "/v1/transfers" },
  undo: { method: "POST", path: "/v1/undo" },
  update_settings: { method: "PATCH", path: "/v1/settings" },
};
