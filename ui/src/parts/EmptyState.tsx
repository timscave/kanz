import { Button } from "./Button";
import "./EmptyState.css";

interface EmptyStateProps {
  /** One plain sentence: "There are no goals yet." */
  readonly sentence: string;
  /** What fills the list. */
  readonly action?: { readonly name: string; readonly onClick: () => void };
}

export function EmptyState({ sentence, action }: EmptyStateProps) {
  return (
    <div className="empty">
      <p>{sentence}</p>
      {action && <Button onClick={action.onClick}>{action.name}</Button>}
    </div>
  );
}
