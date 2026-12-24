import { type FormEvent, useState } from "react";
import { Actions } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { TextField } from "../../parts/Fields";
import { Select, type SelectOption } from "../../parts/Select";
import { type ManageSetupInput, usePreview, useWrite, type What } from "../../store";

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
        <Button type="submit" look="dark" disabled={!isOther || problem !== undefined}>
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
  /** The word on the button. A payee that goes into another is merged. */
  readonly word?: (into: boolean) => string;
  readonly onDone: () => void;
}

/** Deletes one, and says where what it holds goes. The notice says why it was not done. */
export function Delete({ what, id, label, others, word, onDone }: DeleteProps) {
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
      <Actions>
        <Button look="red" onClick={remove}>
          {word?.(into !== null) ?? "Delete"}
        </Button>
      </Actions>
    </>
  );
}
