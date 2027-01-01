import { type DragEvent, type ReactNode, useState } from "react";
import { Button, WordButton } from "../../parts/Button";
import { classes } from "../../parts/classes";
import { EmptyState } from "../../parts/EmptyState";
import { GroupHeading } from "../../parts/GroupHeading";
import { Icon } from "../../parts/Icon";
import { List } from "../../parts/List";
import { Row, RowName, RowWords } from "../../parts/Row";
import { type SetupGroup, useRead, useWrite } from "../../store";
import { CategoryModal, GroupModal, NewModal } from "./CategoryForms";
import { Section } from "./Section";

/** What is open in the modal. */
type Open =
  | { readonly kind: "group" | "category"; readonly id: number }
  | { readonly kind: "new"; readonly group?: SetupGroup };

/** Where a group or a category is: its place in the list, and for a category in its group. */
interface Spot {
  readonly kind: "group" | "category";
  readonly id: number;
  readonly group: number;
  readonly at: number;
}

const ROW = 31;
const HEADING = 40;

/** The groups in two columns, in their order, as even as they get. */
function inColumns(groups: readonly SetupGroup[]): readonly (readonly SetupGroup[])[] {
  const heights = groups.map((group) => HEADING + ROW * group.categories.length);
  const all = heights.reduce((sum, one) => sum + one, 0);
  let cut = 0;
  let above = 0;
  for (const height of heights) {
    // The next group stays on the left while that brings the two closer.
    if (Math.abs(all - 2 * (above + height)) > Math.abs(all - 2 * above)) break;
    above += height;
    cut += 1;
  }
  return [groups.slice(0, cut), groups.slice(cut)];
}

export function Categories() {
  const { data: setup } = useRead("get_setup", {});
  const run = useWrite();
  const [open, setOpen] = useState<Open>();
  const [dragged, setDragged] = useState<Spot>();
  const [over, setOver] = useState<Spot>();
  const groups = setup?.groups ?? [];
  const close = () => setOpen(undefined);

  const group = groups.find((one) => open?.kind === "group" && one.id === open.id);
  const holder = groups.find(
    (one) =>
      open?.kind === "category" && one.categories.some((category) => category.id === open.id),
  );

  /** What was dragged takes the place of what it was dropped on. A group is dropped on a group. */
  const drop = () => {
    if (!dragged || !over) return;
    if (dragged.kind === "group") {
      const position = groups.findIndex((one) => one.id === over.group);
      if (dragged.group !== over.group) {
        run("manage_setup", { action: "move", what: "group", target: dragged.id, position });
      }
    } else if (dragged.id !== over.id) {
      const to = { group: over.group, position: over.kind === "group" ? 0 : over.at };
      run("manage_setup", { action: "move", what: "category", target: dragged.id, ...to });
    }
  };
  const place = (spot: Spot, children: ReactNode) => {
    const isOver = dragged && over?.id === spot.id && dragged.id !== spot.id;
    const comesDown = dragged?.kind === spot.kind && dragged.group === spot.group;
    return (
      // biome-ignore lint/a11y/noStaticElementInteractions: the modal has the same by keyboard
      <div
        key={spot.id}
        className={classes(
          "setup-place",
          isOver && (comesDown && dragged.at < spot.at ? "drop-under" : "drop-over"),
        )}
        draggable
        onDragStart={(event: DragEvent) => {
          event.stopPropagation();
          event.dataTransfer.effectAllowed = "move";
          setDragged(spot);
        }}
        onDragOver={(event) => {
          if (!dragged) return;
          event.preventDefault();
          if (over?.id !== spot.id) setOver(spot);
        }}
        onDrop={(event) => {
          event.preventDefault();
          drop();
        }}
        onDragEnd={() => {
          setDragged(undefined);
          setOver(undefined);
        }}
      >
        {children}
      </div>
    );
  };

  const modal = group ? (
    <GroupModal key={group.id} group={group} groups={groups} onClose={close} />
  ) : holder && open?.kind === "category" ? (
    <CategoryModal key={open.id} id={open.id} group={holder} groups={groups} onClose={close} />
  ) : open?.kind === "new" ? (
    <NewModal key={`new ${open.group?.id}`} group={open.group} onClose={close} />
  ) : undefined;

  return (
    <Section
      id="categories"
      actions={
        <Button icon="plus" onClick={() => setOpen({ kind: "new" })}>
          New group
        </Button>
      }
    >
      {groups.length === 0 ? (
        <EmptyState
          sentence="There are no groups yet."
          action={{ name: "New group", onClick: () => setOpen({ kind: "new" }) }}
        />
      ) : (
        <List label="Groups and categories" className="setup-columns">
          {inColumns(groups).map((column, side) => (
            <div key={side === 0 ? "left" : "right"}>
              {column.map((one) => (
                <div key={one.id}>
                  {place(
                    { kind: "group", id: one.id, group: one.id, at: groups.indexOf(one) },
                    <GroupHeading
                      name={one.name}
                      colour={one.colour}
                      words={one.hidden ? "Hidden" : undefined}
                      grip
                      onOpen={() => setOpen({ kind: "group", id: one.id })}
                      action={
                        <WordButton
                          aria-label={`Add category to ${one.name}`}
                          onClick={() => setOpen({ kind: "new", group: one })}
                        >
                          Add category
                        </WordButton>
                      }
                    />,
                  )}
                  {one.categories.map((category, at) =>
                    place(
                      { kind: "category", id: category.id, group: one.id, at },
                      <Row
                        columns="14px minmax(0, 1fr) auto"
                        gap={8}
                        selected={open?.kind === "category" && open.id === category.id}
                        onOpen={() => setOpen({ kind: "category", id: category.id })}
                      >
                        <Icon name="grip" size={14} stroke={2.4} />
                        <RowName>{category.name}</RowName>
                        <RowWords>{category.hidden ? "Hidden" : category.target}</RowWords>
                      </Row>,
                    ),
                  )}
                </div>
              ))}
            </div>
          ))}
        </List>
      )}
      {modal}
    </Section>
  );
}
