import { useState } from "react";
import { Button } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { Actions, Hint, Lead } from "../../parts/Details";
import { TextField } from "../../parts/Fields";
import { Modal } from "../../parts/Modal";
import { Says } from "../../parts/Says";
import { Select } from "../../parts/Select";
import { HUES, hue } from "../../parts/types";
import { type ManageSetupInput, type SetupGroup, usePreview, useUnsaved } from "../../store";
import { Delete, Edit, Moves } from "./Edit";
import { type AtOnce, useAtOnce } from "./useAtOnce";

interface HidingProps {
  readonly what: "group" | "category";
  readonly id: number;
  readonly hidden: boolean;
  readonly atOnce: AtOnce;
}

function Hiding({ what, id, hidden, atOnce }: HidingProps) {
  return (
    <Button onClick={() => atOnce.run({ action: hidden ? "show" : "hide", what, target: id })}>
      {hidden ? "Show again" : "Hide"}
    </Button>
  );
}

interface GroupModalProps {
  readonly group: SetupGroup;
  readonly groups: readonly SetupGroup[];
  readonly onClose: () => void;
}

export function GroupModal({ group, groups, onClose }: GroupModalProps) {
  const atOnce = useAtOnce();
  const { id, name, colour, hidden, categories } = group;
  const one = { what: "group", id, atOnce } as const;
  return (
    <Edit
      {...one}
      name={name}
      about={categories.length === 1 ? "1 category" : `${categories.length} categories`}
      onClose={onClose}
    >
      <section>
        <Lead>Its place and its colour</Lead>
        <Actions>
          <Moves {...one} at={groups.indexOf(group)} count={groups.length} />
          <Hiding {...one} hidden={hidden} />
        </Actions>
        {/* biome-ignore lint/a11y/useSemanticElements: a fieldset cannot be laid out as a line */}
        <div className="hues" role="group" aria-label="Colour">
          {HUES.map((other, at) => (
            <button
              key={other}
              type="button"
              className={classes("hue", other === colour && "on")}
              style={hue(other)}
              aria-label={`Colour ${at + 1}`}
              aria-pressed={other === colour}
              onClick={() =>
                other !== colour &&
                atOnce.run({ action: "recolour", what: "group", target: id, colour: other })
              }
            />
          ))}
        </div>
      </section>
      <section>
        <Delete
          {...one}
          label="Delete it, and put its categories in"
          others={categories.length > 0 ? groups : undefined}
          onDone={onClose}
        />
      </section>
    </Edit>
  );
}

export function CategoryModal({
  id,
  group,
  groups,
  onClose,
}: GroupModalProps & { readonly id: number }) {
  const atOnce = useAtOnce();
  const at = group.categories.findIndex((one) => one.id === id);
  const category = group.categories[at];
  if (!category) return null;
  const { name, target, hidden, uses } = category;
  const one = { what: "category", id, atOnce } as const;
  const others = groups.flatMap((holder) =>
    holder.categories.map((other) => ({
      id: other.id,
      name: other.name,
      colour: holder.colour,
      words: holder.name,
    })),
  );
  return (
    <Edit
      {...one}
      name={name}
      about={`${uses === 1 ? "1 transaction" : `${uses} transactions`}${
        target ? `, ${target}` : ""
      }. Its target is changed in Budget.`}
      onClose={onClose}
    >
      <section>
        <Lead>Its group and its place</Lead>
        <Actions>
          <Select
            look="line"
            label="Group"
            options={groups.map((other) => ({
              id: other.id,
              name: other.name,
              colour: other.colour,
            }))}
            value={group.id}
            onChange={(to) =>
              to !== group.id &&
              atOnce.run({ action: "move", what: "category", target: id, group: to })
            }
          />
          <Moves {...one} at={at} count={group.categories.length} />
          <Hiding {...one} hidden={hidden} />
        </Actions>
      </section>
      <section>
        <Delete
          {...one}
          label="Delete it, and put what it holds in"
          others={others}
          onDone={onClose}
        />
      </section>
    </Edit>
  );
}

interface NewModalProps {
  /** The group of a new category. A new group without it. */
  readonly group: SetupGroup | undefined;
  readonly onClose: () => void;
}

/** A new group, or a new category. It stays open with an empty field, for the next one. */
export function NewModal({ group, onClose }: NewModalProps) {
  const [name, setName] = useState("");
  const atOnce = useAtOnce();
  const input: ManageSetupInput = group
    ? { action: "add", what: "category", group: group.id, name }
    : { action: "add", what: "group", name };
  const isEmpty = name.trim() === "";
  const { problem } = usePreview("manage_setup", isEmpty ? undefined : input);
  useUnsaved(!isEmpty);

  const add = () => {
    if (!isEmpty && !problem) atOnce.run(input, () => setName(""));
  };
  return (
    <Modal
      title={group ? "New category" : "New group"}
      width={380}
      onClose={onClose}
      onSubmit={add}
      foot={
        <>
          <Button onClick={onClose}>{atOnce.hasDone && isEmpty ? "Done" : "Cancel"}</Button>
          <Button
            type="submit"
            look="main"
            disabled={isEmpty || problem !== undefined}
            why={isEmpty ? "Type a name" : undefined}
          >
            Add
          </Button>
        </>
      }
    >
      {group && <Hint>{group.name}</Hint>}
      <TextField label="Name" value={name} onChange={setName} autoFocus error={problem?.message} />
      <Says text={atOnce.did} problem={atOnce.problem} />
    </Modal>
  );
}
