import type { ReactNode } from "react";
import { useParams } from "react-router";
import { Frame } from "../frame/Frame";
import { Parts } from "./Parts";
import { BudgetScene } from "./scenes/BudgetScene";
import { ConflictScene } from "./scenes/ConflictScene";
import { OpenScene, TransactionDrawerScene } from "./scenes/OpenScenes";
import { SearchScene } from "./scenes/SearchScene";
import { MANY, NewTransaction, ReconcileModal, SpendingScene } from "./scenes/SpendingScene";

/** Mocks made of the parts, to be laid over their pictures by `scripts/compare.mjs --scene`. */
const SCENES: Readonly<Record<string, { readonly path: string; readonly page: ReactNode }>> = {
  budget: { path: "/budget", page: <OpenScene /> },
  "budget-open": { path: "/budget", page: <OpenScene open="Eating out" /> },
  "budget-folded": {
    path: "/budget",
    page: (
      <OpenScene
        split={7}
        folded={[
          "Health",
          "Car",
          "Home",
          "Subscriptions",
          "Giving",
          "Education",
          "Parents",
          "Pets",
          "Taxes",
          "Tech",
        ]}
      />
    ),
  },
  spending: { path: "/spending", page: <SpendingScene notice /> },
  "long-list": { path: "/spending", page: <SpendingScene items={MANY} /> },
  "spending-add": {
    path: "/spending",
    page: <SpendingScene over={(onClose) => <NewTransaction onClose={onClose} />} />,
  },
  "account-reconcile": {
    path: "/accounts/1",
    page: <SpendingScene over={(onClose) => <ReconcileModal onClose={onClose} />} />,
  },
  search: { path: "/budget", page: <BudgetScene over={<SearchScene />} /> },
  drawer: { path: "/budget", page: <OpenScene open="Eating out" /> },
  "drawer-form": { path: "/budget", page: <OpenScene open="Vacation" starts="goal" /> },
  "drawer-long": { path: "/spending", page: <TransactionDrawerScene notice /> },
  "modal-question": { path: "/budget", page: <OpenScene starts="question" /> },
  "modal-not-ready": { path: "/budget", page: <OpenScene starts="unready" /> },
  "modal-form": { path: "/budget", page: <OpenScene starts="transaction" /> },
  "modal-long": { path: "/budget", page: <OpenScene starts="split" /> },
  "modal-wide": { path: "/budget", page: <OpenScene starts="terms" /> },
  "modal-over-drawer": {
    path: "/budget",
    page: <OpenScene open="Eating out" starts="transaction" />,
  },
  popover: { path: "/budget", page: <OpenScene open="Groceries" starts="assign" /> },
  "popover-refused": { path: "/budget", page: <OpenScene open="Groceries" starts="refused" /> },
  "popover-select": { path: "/budget", page: <OpenScene open="Eating out" starts="move" /> },
  conflict: { path: "/conflicts", page: <ConflictScene open={14} /> },
  "conflict-waits": { path: "/conflicts", page: <ConflictScene open={14} waits /> },
  "conflict-changed": { path: "/conflicts", page: <ConflictScene open={14} is="changed" /> },
  "conflict-gone": { path: "/conflicts", page: <ConflictScene open={14} is="gone" /> },
  "popover-at-the-end": { path: "/budget", page: <OpenScene open="New laptop" starts="move" /> },
};

/** Every part in every state, and the scenes. In the mock mode only. */
export function Gallery() {
  const { scene } = useParams();
  const shown = scene === undefined ? undefined : SCENES[scene];
  return (
    <Frame key={scene} path={shown?.path ?? "/gallery"}>
      {shown?.page ?? <Parts scenes={Object.keys(SCENES)} />}
    </Frame>
  );
}
