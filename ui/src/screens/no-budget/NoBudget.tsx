import { Words } from "../../parts/Words";
import type { Problem } from "../../store";
import "./NoBudget.css";

/**
 * In place of the whole app while the server has no budget to show: the one of a copy has still to come,
 * or somebody put another file in its place. The page goes on asking, and shows the budget once it is
 * there.
 */
export function NoBudget({ problem }: { readonly problem: Problem }) {
  return (
    <main className="no-budget">
      <h1>There is no budget to show</h1>
      <div role="alert">
        <p>{problem.message}</p>
        {problem.next && (
          <p>
            <Words text={problem.next} />
          </p>
        )}
      </div>
    </main>
  );
}
