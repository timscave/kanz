import type { ReactNode } from "react";
import { useParams } from "react-router";
import { Frame } from "../frame/Frame";
import { Parts } from "./Parts";
import { BudgetScene } from "./scenes/BudgetScene";
import { SearchScene } from "./scenes/SearchScene";
import { MANY, ReconcileForm, SpendingScene, TransactionForm } from "./scenes/SpendingScene";

/** Mocks made of the parts, to be laid over their pictures by `scripts/compare.mjs --scene`. */
const SCENES: Readonly<Record<string, { readonly path: string; readonly page: ReactNode }>> = {
  budget: { path: "/budget", page: <BudgetScene /> },
  "budget-open": { path: "/budget", page: <BudgetScene open="Eating out" /> },
  "budget-folded": {
    path: "/budget",
    page: (
      <BudgetScene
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
    page: <SpendingScene band={(onClose) => <TransactionForm onClose={onClose} />} />,
  },
  "account-reconcile": {
    path: "/accounts/1",
    page: <SpendingScene band={(onClose) => <ReconcileForm onClose={onClose} />} />,
  },
  search: { path: "/budget", page: <BudgetScene over={<SearchScene />} /> },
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
