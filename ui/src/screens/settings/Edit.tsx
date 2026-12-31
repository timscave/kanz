import { type FormEvent, useState } from "react";
import { Actions } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { TextField } from "../../parts/Fields";
import { Select, type SelectOption } from "../../parts/Select";
import { type ManageSetupInput, usePreview, useUnsaved, useWrite, type What } from "../../store";

interface OneOf {
  readonly what: What;
  readonly id: number;
}

/** Its name, and the way to give it another. */
export function Rename({ what, id, name }: OneOf & { readonly name: string }) {
  const [typed, setTyped] = useState(name);
  const run = useWrite();
  const input: ManageSetupInput = { action: "rename", what, target: id, name: typed };
  const isOther = typed.trim() !== name;
  const { problem } = usePreview("manage_setup", isOther ? input : undefined);
  useUnsaved(isOther);

  const rename = (event: FormEvent) => {
    event.preventDefault();
    if (isOther && !problem) run("manage_setup", input);
  };
  return (
    <form onSubmit={rename}>
      <TextField
        label="Name"
        value={typed}
        onChange={setTyped}
        autoFocus
        error={problem?.message}
      />
      <Actions>
        <Button
          type="submit"
          look="main"
          disabled={!isOther || problem !== undefined}
          why={isOther ? undefined : "Type another name"}
        >
          Rename
        </Button>
      </Actions>
    </form>
  );
}

interface DeleteProps extends OneOf {
  /** Over the list of the others: "What it holds goes to". */
  readonly label: string;
  /** Without them it can only be deleted while it holds nothing. */
  readonly others?: readonly SelectOption[];
  readonly onDone: () => void;
}

/** Deletes one, and says where what it holds goes. The notice says why it was not done. */
export function Delete({ what, id, label, others, onDone }: DeleteProps) {
  const [into, setInto] = useState<SelectOption["id"] | null>(null);
  const run = useWrite();
  const remove = async () => {
    const input: ManageSetupInput = { action: "delete", what, target: id, into };
    const sent = run("manage_setup", input);
    if (sent.predicted || (await sent).result) onDone();
  };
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
        <Button look="danger" icon="trash" onClick={remove}>
          Delete
        </Button>
      </Actions>
    </>
  );
}
