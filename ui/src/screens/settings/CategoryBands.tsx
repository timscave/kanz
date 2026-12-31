import { type FormEvent, useState } from "react";
import { Actions, Band, BandTitle, Hint, Lead } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { TextField } from "../../parts/Fields";
import { Select } from "../../parts/Select";
import { HUES, hue } from "../../parts/types";
import {
  type ManageSetupInput,
  type SetupGroup,
  usePreview,
  useUnsaved,
  useWrite,
} from "../../store";
import { Delete, Rename } from "./Edit";

const COLUMNS = "clamp(250px, 28.85cqi, 300px) minmax(0, 1fr) clamp(250px, 28.85cqi, 300px)";

interface MovesProps {
  readonly what: "group" | "category";
  readonly id: number;
  /** Its place, and how many there are. */
  readonly at: number;
  readonly count: number;
}

/** What dragging does, for the keyboard. */
function Moves({ what, id, at, count }: MovesProps) {
  const run = useWrite();
  const move = (position: number) =>
    run("manage_setup", { action: "move", what, target: id, position });
  return (
    <>
      <Button disabled={at === 0} onClick={() => move(at - 1)}>
        Move up
      </Button>
      <Button disabled={at === count - 1} onClick={() => move(at + 1)}>
        Move down
      </Button>
    </>
  );
}

function Hiding({
  what,
  id,
  hidden,
}: Pick<MovesProps, "what" | "id"> & { readonly hidden: boolean }) {
  const run = useWrite();
  return (
    <Button
      onClick={() => run("manage_setup", { action: hidden ? "show" : "hide", what, target: id })}
    >
      {hidden ? "Show again" : "Hide"}
    </Button>
  );
}

interface GroupBandProps {
  readonly group: SetupGroup;
  readonly groups: readonly SetupGroup[];
  readonly onClose: () => void;
}

export function GroupBand({ group, groups, onClose }: GroupBandProps) {
  const run = useWrite();
  const { id, name, colour, hidden, categories } = group;
  return (
    <Band label={name} columns={COLUMNS} onClose={onClose}>
      <div>
        <BandTitle
          title={name}
          words={categories.length === 1 ? "1 category" : `${categories.length} categories`}
        />
        <Rename what="group" id={id} name={name} />
      </div>
      <div>
        <Lead>Its place and its colour</Lead>
        <Actions>
          <Moves what="group" id={id} at={groups.indexOf(group)} count={groups.length} />
          <Hiding what="group" id={id} hidden={hidden} />
        </Actions>
        {/* biome-ignore lint/a11y/useSemanticElements: a fieldset cannot be laid out as a line */}
        <div className="hues" role="group" aria-label="Colour">
          {HUES.map((one, at) => (
            <button
              key={one}
              type="button"
              className={classes("hue", one === colour && "on")}
              style={hue(one)}
              aria-label={`Colour ${at + 1}`}
              aria-pressed={one === colour}
              onClick={() =>
                one !== colour &&
                run("manage_setup", { action: "recolour", what: "group", target: id, colour: one })
              }
            />
          ))}
        </div>
      </div>
      <div>
        <Delete
          what="group"
          id={id}
          label="Delete it, and put its categories in"
          others={categories.length > 0 ? groups : undefined}
          onDone={onClose}
        />
      </div>
    </Band>
  );
}

export function CategoryBand({
  id,
  group,
  groups,
  onClose,
}: GroupBandProps & { readonly id: number }) {
  const run = useWrite();
  const at = group.categories.findIndex((one) => one.id === id);
  const category = group.categories[at];
  if (!category) return null;
  const { name, target, hidden, uses } = category;
  const others = groups.flatMap((one) =>
    one.categories.map((other) => ({
      id: other.id,
      name: other.name,
      colour: one.colour,
      words: one.name,
    })),
  );
  return (
    <Band label={name} columns={COLUMNS} onClose={onClose}>
      <div>
        <BandTitle title={name} words={group.name} />
        <Rename what="category" id={id} name={name} />
      </div>
      <div>
        <Lead>Its group and its place</Lead>
        <Actions>
          <Select
            look="line"
            label="Group"
            options={groups.map((one) => ({ id: one.id, name: one.name, colour: one.colour }))}
            value={group.id}
            onChange={(to) =>
              to !== group.id &&
              run("manage_setup", { action: "move", what: "category", target: id, group: to })
            }
          />
          <Moves what="category" id={id} at={at} count={group.categories.length} />
          <Hiding what="category" id={id} hidden={hidden} />
        </Actions>
        <Hint>
          {uses === 1 ? "1 transaction" : `${uses} transactions`}
          {target && `, ${target}`}. Its target is changed in Budget.
        </Hint>
      </div>
      <div>
        <Delete
          what="category"
          id={id}
          label="Delete it, and put what it holds in"
          others={others}
          onDone={onClose}
        />
      </div>
    </Band>
  );
}

interface NewBandProps {
  /** The group of a new category. A new group without it. */
  readonly group: SetupGroup | undefined;
  readonly onClose: () => void;
}

export function NewBand({ group, onClose }: NewBandProps) {
  const [name, setName] = useState("");
  const run = useWrite();
  const input: ManageSetupInput = group
    ? { action: "add", what: "category", group: group.id, name }
    : { action: "add", what: "group", name };
  const { problem } = usePreview("manage_setup", name.trim() ? input : undefined);
  useUnsaved(name.trim() !== "");

  const add = (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim() || problem) return;
    run("manage_setup", input);
    // The field stays, for the next one.
    setName("");
  };
  const title = group ? "New category" : "New group";
  return (
    <Band label={title} columns={COLUMNS} onClose={onClose}>
      <div>
        <BandTitle title={title} words={group?.name} />
      </div>
      <form onSubmit={add}>
        <TextField
          label="Name"
          value={name}
          onChange={setName}
          autoFocus
          error={problem?.message}
        />
        <Actions>
          <Button
            type="submit"
            look="main"
            disabled={!name.trim() || problem !== undefined}
            why={name.trim() ? undefined : "Type a name"}
          >
            Add
          </Button>
        </Actions>
      </form>
      <div />
    </Band>
  );
}
