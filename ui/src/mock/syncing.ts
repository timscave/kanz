import type { Moment, Problem, SyncReason, SyncState, SyncView } from "../api/generated";

/** What a copy says of what is changed on it. */
const KEPT = "What you change meanwhile is kept here.";
/** The same on one that has no budget yet. */
export const NOTHING_HERE = "No change can be made here until the budget is here.";
const WHEN: Moment = { at: 1_797_325_920, text: "today at 09:12" };
const MAIN = { address: "http://100.64.0.10:4765", kanz: "0.3.0" };

const alone: SyncView = {
  role: "main",
  text: "This computer is the main server",
  queued: 0,
  conflicts: 0,
};
const copy = (state: SyncState, text: string, more: Partial<SyncView> = {}): SyncView => ({
  role: "copy",
  state,
  text,
  main: MAIN,
  synced: { version: 698, when: WHEN },
  queued: 0,
  conflicts: 0,
  ...more,
});
const asks = (reason: SyncReason, text: string, next: string, kept = ` ${KEPT}`): SyncView =>
  copy("needs_attention", text, { reason, next: next + kept });

/** Every state of `docs/plan.md`, "The words of syncing". `?sync=` in the address chooses one. */
export const SYNCS = {
  alone,
  connected: copy("connected", "Up to date"),
  sending: copy("syncing", "Sending 2 of 3 changes", { queued: 2, sending: { number: 2, of: 3 } }),
  "sending-one": copy("syncing", "Sending 1 change", { queued: 1, sending: { number: 1, of: 1 } }),
  "syncing-queue": copy("syncing", "Syncing, 3 changes queued", { queued: 3 }),
  syncing: copy("syncing", "Getting the latest changes"),
  downloading: copy("syncing", "Getting the whole budget"),
  offline: copy("offline", "Offline"),
  "offline-queue": copy("offline", "Offline, 3 changes queued", { queued: 3 }),
  "offline-lost": copy(
    "offline",
    "Offline, 3 changes queued, and the budget file here is damaged",
    {
      queued: 3,
      next: "The budget file on this computer is damaged. The 3 changes that wait are safe, and a new file comes by itself once this computer syncs again. A whole one is kept in /home/sample/.local/share/kanz/offline.db.",
    },
  ),
  "older-here": asks(
    "other_format",
    "Kanz is older here than on the main server",
    "Update Kanz on this computer.",
  ),
  "older-there": asks(
    "other_format",
    "Kanz is older on the main server than here",
    "Update Kanz on the main server.",
  ),
  "other-budget": asks(
    "other_budget",
    "The main server has another budget",
    "Make a file there with `kanz devices add`, connect again with it, and choose which budget to keep.",
  ),
  replaced: asks(
    "replaced",
    "The main server has changed",
    "Another computer took its place, or its budget was put back to an earlier day. Make a file with `kanz devices add` on the computer that is the main server now, and connect again with it.",
  ),
  "main-replaced": {
    ...alone,
    reason: "replaced",
    text: "This computer is not the main server any more",
    next: "You can look at the budget here, and change nothing. Make a file with `kanz devices add` on the new main server, and connect with it.",
  },
  "two-main-servers": {
    ...alone,
    reason: "two_main_servers",
    text: "Another computer is a main server of this budget too",
    next: "The one at http://100.64.0.10:4765 says so. What is changed on one of the two is not on the other. To keep this one, stop Kanz here and run `kanz promote --yes`: the other one stops then. To keep the other one, make a file there with `kanz devices add`, and connect this one with it.",
  },
  "old-main-server-refuses": {
    ...alone,
    reason: "old_main_server_refuses",
    text: "The old main server cannot be told that this computer took its place",
    next: "The one at http://100.64.0.10:4765 answers, and does not take this computer any more. It may go on as a main server, and what is changed there is not here. Make a file here with `kanz devices add` and connect that one with it, or turn it off.",
  },
  "disk-full-here": asks(
    "disk_full",
    "The disk of this computer is full",
    "Make room on it. No change can be made here until then.",
    "",
  ),
  "disk-full-there": asks(
    "disk_full",
    "The disk of the main server is full",
    "Make room on the main server.",
  ),
  revoked: asks(
    "revoked",
    "This computer has lost its access",
    "Make a new file on the main server with `kanz devices add`, and connect again with it.",
  ),
  unable: asks(
    "unable",
    "This computer cannot write the budget",
    "Look that the folder /home/sample/.local/share/kanz and all that is in it are yours, that you may write there, and that the disk works. Then sync now.",
    "",
  ),
  damaged: asks(
    "damaged",
    "What came from the main server does not add up",
    "Run `kanz check` on the main server. Once the budget adds up there, sync now.",
  ),
} as const satisfies Readonly<Record<string, SyncView>>;
export type SyncName = keyof typeof SYNCS;

/** The same state on a copy whose budget is not there. */
export const withoutBudget = (view: SyncView): SyncView => ({
  ...view,
  next: view.next?.replace(KEPT, NOTHING_HERE),
});

const refused = (message: string, next: string, code: Problem["code"] = "refused"): Problem => ({
  code,
  message,
  next,
});

/** Why a connect is refused, by the name of the file: `/media/usb/no-answer.kanz`. */
export const REFUSALS = {
  "no-answer": refused(
    "The main server does not answer.",
    "See that it is on and on the same private network, then connect again.",
  ),
  revoked: refused(
    "The main server does not accept this file.",
    "Make a new one on the main server with `kanz devices add`.",
  ),
  "older-here": refused(
    "Kanz is older here than on the main server.",
    "Update Kanz on this computer, then connect again.",
    "other_format",
  ),
  "older-there": refused(
    "Kanz is older on the main server than here.",
    "Update Kanz on the main server, then connect again.",
    "other_format",
  ),
  "not-current": refused(
    "That computer is not the main server.",
    "Make the file on the one that is.",
    "replaced",
  ),
  "no-budget": refused(
    "There is no budget on the main server yet.",
    "Start one there, or bring one with `kanz backups restore`, then connect again.",
  ),
  "disk-full-here": refused(
    "The disk of this computer is full.",
    "Make room on it, then connect again.",
    "disk_full",
  ),
  "disk-full-there": refused(
    "The disk of the main server is full.",
    "Make room on the main server, then connect again.",
    "disk_full",
  ),
  damaged: refused(
    "What came from the main server does not add up.",
    "Run `kanz check` on the main server, then connect again.",
  ),
} as const satisfies Readonly<Record<string, Problem>>;
/** Any other file. It never says what is in it. */
export const NOT_A_FILE = refused(
  "This is not a file that `kanz devices add` made.",
  "Choose the one it made on the main server.",
);

const many = (count: number, one: string) => `${count} ${one}${count === 1 ? "" : "s"}`;

const KEPT_IN = "The one that is here is kept in `backups/`";
const REPLACE = "To put the one of the main server in its place, connect with `replace`.";

/** "3 changes are queued and 2 conflicts are not settled". Nothing when nothing waits. */
function whatWaits({ queued, conflicts }: SyncView): string {
  return [
    queued > 0 && `${many(queued, "change")} ${queued === 1 ? "is" : "are"} queued`,
    conflicts > 0 && `${many(conflicts, "conflict")} ${conflicts === 1 ? "is" : "are"} not settled`,
  ]
    .filter(Boolean)
    .join(" and ");
}

/** What is asked when the budget is the same one, and has changes of this computer alone. What waits for
 * it stays in the list of conflicts. */
export function ownChangesOf(view: SyncView): Problem {
  const here = "The budget here has changes that the main server does not have.";
  const waits = whatWaits(view);
  if (!waits) return refused(here, `${REPLACE} ${KEPT_IN}.`, "needs_choice");
  const isOne = view.queued + view.conflicts === 1;
  const stays = isOne
    ? "it is set aside and never sent. It stays in the list of conflicts, so that you can make it again yourself."
    : "they are set aside and never sent. They stay in the list of conflicts, so that you can make them again yourself.";
  return refused(
    `${here} ${waits}. If you replace the budget, ${stays}`,
    `${REPLACE} ${KEPT_IN}, without ${isOne ? "it" : "them"}.`,
    "needs_choice",
  );
}

/** What is asked before another budget goes, with what waits for it. Its file may be missing. */
export function choiceOf(view: SyncView, isHere = true): Problem {
  const { queued, conflicts } = view;
  const here = isHere
    ? "This computer has another budget: 6 accounts and 668 changes, last changed today at 09:12."
    : "This computer has another budget, and the file of it is missing or damaged.";
  const replace = "connect with `replace`.";
  const waits = whatWaits(view);
  if (!waits) return refused(here, `${REPLACE} ${KEPT_IN}.`, "needs_choice");
  const isOne = queued + conflicts === 1;
  const leaves = isOne ? "it is never sent and leaves" : "they are never sent and leave";
  const them = isOne ? "it" : "them";
  const changes = queued === 1 ? "change" : many(queued, "change");
  const first =
    queued > 0 ? `To have the ${changes} in this budget first, keep it and disconnect. ` : "";
  return refused(
    `${here} ${waits}. If you replace the budget, ${leaves} the list.`,
    isHere
      ? `${first}To replace it, ${replace} ${KEPT_IN}, without ${them}.`
      : `To keep ${them}, let this computer get its budget from its own main server again first: sync now. To replace the budget, ${replace} The list is kept in \`backups/\`.`,
    "needs_choice",
  );
}
