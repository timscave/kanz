import { type ReactNode, useState } from "react";
import { Button } from "../../parts/Button";
import { Actions, Facts, Hint } from "../../parts/Details";
import { TextField } from "../../parts/Fields";
import { Modal } from "../../parts/Modal";
import { Says } from "../../parts/Says";
import { Select, type SelectOption } from "../../parts/Select";
import {
  type ManageSetupInput,
  useCommit,
  usePreview,
  useUnsaved,
  useWrite,
  type What,
} from "../../store";
import type { AtOnce } from "./useAtOnce";

interface OneOf {
  readonly what: What;
  readonly id: number;
  /** What the modal does at once, and how it went. */
  readonly atOnce: AtOnce;
}

interface EditProps extends OneOf {
  readonly name: string;
  /** What there is to know about it: figures, or a few words. */
  readonly about: string | readonly (readonly [string, string])[];
  readonly onClose: () => void;
  readonly children: ReactNode;
}

/**
 * The modal of a group, a category or an account. Its name is a field, and the button that commits gives it
 * another one. What is in `children` is done at once, and the modal stays open.
 */
export function Edit({ what, id, atOnce, name, about, onClose, children }: EditProps) {
  const [typed, setTyped] = useState(name);
  const run = useWrite();
  const input: ManageSetupInput = { action: "rename", what, target: id, name: typed };
  const isOther = typed.trim() !== name;
  const preview = usePreview("manage_setup", isOther ? input : undefined);
  const { commit, problem: refused } = useCommit(input, onClose);
  const problem = refused ?? preview.problem;
  useUnsaved(isOther);

  const rename = () => {
    if (isOther && !problem) commit((quiet) => run("manage_setup", input, { quiet }));
  };
  return (
    <Modal
      title={name}
      onClose={onClose}
      onSubmit={rename}
      foot={
        <>
          <Button onClick={onClose}>{atOnce.hasDone && !isOther ? "Done" : "Cancel"}</Button>
          <Button
            type="submit"
            look="main"
            disabled={!isOther || problem !== undefined}
            why={isOther ? undefined : "Type another name"}
          >
            Rename
          </Button>
        </>
      }
    >
      {typeof about === "string" ? <Hint>{about}</Hint> : <Facts facts={about} />}
      <TextField
        label="Name"
        value={typed}
        onChange={setTyped}
        autoFocus
        error={problem?.message}
      />
      {children}
      <Says text={atOnce.did} problem={atOnce.problem} />
    </Modal>
  );
}

interface MovesProps extends OneOf {
  /** Its place, and how many there are. */
  readonly at: number;
  readonly count: number;
}

/** What dragging does, for the keyboard. */
export function Moves({ what, id, atOnce, at, count }: MovesProps) {
  const move = (position: number) => atOnce.run({ action: "move", what, target: id, position });
  return (
    <>
      <Button
        disabled={at === 0}
        why={count === 1 ? "It is the only one" : "It is the first"}
        onClick={() => move(at - 1)}
      >
        Move up
      </Button>
      <Button
        disabled={at === count - 1}
        why={count === 1 ? undefined : "It is the last"}
        onClick={() => move(at + 1)}
      >
        Move down
      </Button>
    </>
  );
}

interface DeleteProps extends OneOf {
  /** Over the list of the others: "What it holds goes to". */
  readonly label?: string;
  /** Without them it can only be deleted while it holds nothing. */
  readonly others?: readonly SelectOption[];
  readonly onDone: () => void;
}

/** Deletes one, and says where what it holds goes. */
export function Delete({ what, id, atOnce, label = "", others, onDone }: DeleteProps) {
  const [into, setInto] = useState<SelectOption["id"] | null>(null);
  return (
    <>
      {others && (
        <Select
          label={label}
          placeholder="Nowhere"
          options={others.filter((other) => other.id !== id)}
          value={into}
          onChange={setInto}
        />
      )}
      <Actions apart>
        <Button
          look="danger"
          icon="trash"
          onClick={() => atOnce.run({ action: "delete", what, target: id, into }, onDone)}
        >
          Delete
        </Button>
      </Actions>
    </>
  );
}
