import { useState } from "react";
import { Page, PageHeader } from "../../frame/Page";
import { conflictsOf } from "../../mock/conflicts";
import { List } from "../../parts/List";
import { Row, RowName } from "../../parts/Row";
import { ConflictDrawer } from "../../screens/conflicts/Choice";
import type { OpenConflict } from "../../screens/conflicts/useOpenConflict";
import "../../screens/conflicts/Conflicts.css";

const LIST = conflictsOf(7);

interface ConflictSceneProps {
  /** The number of the one that is open. */
  readonly open: number;
  readonly is?: OpenConflict["is"];
  /** Keep mine was pressed, and the main server has not answered. */
  readonly waits?: boolean;
}

/** The drawer of a conflict in the states that no address of the mock mode reaches. */
export function ConflictScene({ open: first, is = "open", waits }: ConflictSceneProps) {
  const [open, setOpen] = useState<{ id: number; beside: boolean } | undefined>({
    id: first,
    beside: false,
  });
  const at = LIST.findIndex(({ conflict }) => conflict === open?.id);
  const conflict = LIST[at];
  const go = (id: number, beside = false) => setOpen({ id, beside });
  return (
    <Page
      drawer={
        open &&
        conflict && (
          <ConflictDrawer
            key={open.id}
            open={{ conflict, at, is, turn: 0 }}
            settling={waits ? { conflict: open.id, keep: "mine" } : undefined}
            beside={open.beside}
            onKeep={() => {}}
            onNext={() => go(LIST[(at + 1) % LIST.length]?.conflict ?? first)}
            onClose={() => setOpen(undefined)}
          />
        )
      }
    >
      <PageHeader
        title="Conflicts"
        figures={[{ value: String(LIST.length), words: "to settle" }]}
      />
      <List label="Conflicts" className="conflicts" onWalk={open && ((id) => go(Number(id), true))}>
        {LIST.map(({ conflict: id, mine }) => (
          <Row key={id} id={id} selected={id === open?.id} onOpen={() => go(id)}>
            <RowName>{mine.did}</RowName>
          </Row>
        ))}
      </List>
    </Page>
  );
}
