import { useMemo, useState } from "react";
import { Actions, Band, BandTitle, Hint, Lead } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { EmptyState } from "../../parts/EmptyState";
import { SearchField } from "../../parts/Fields";
import { matching, plain } from "../../parts/match";
import { Row, RowName, RowWords } from "../../parts/Row";
import { VirtualList } from "../../parts/VirtualList";
import { type SetupPayee, useRead, useWrite } from "../../store";
import { Delete, Rename } from "./Edit";
import { Section } from "./Section";

const NONE: readonly SetupPayee[] = [];
const keyOf = (payee: SetupPayee) => payee.id;
const times = (uses: number) => (uses === 1 ? "1 transaction" : `${uses} transactions`);

export function Payees() {
  const { data: setup } = useRead("get_setup", {});
  const [typed, setTyped] = useState("");
  const [open, setOpen] = useState<number>();
  const payees = setup?.payees ?? NONE;
  const names = useMemo(() => payees.map((payee) => plain(payee.name)), [payees]);
  const found = useMemo(
    () => matching(names, typed).flatMap((index) => payees[index] ?? []),
    [names, payees, typed],
  );
  const opened = payees.find((payee) => payee.id === open);

  return (
    <Section
      id="payees"
      actions={<SearchField label="Search the payees" value={typed} onChange={setTyped} />}
      band={
        opened && (
          <PayeeBand
            key={opened.id}
            payee={opened}
            payees={payees}
            onClose={() => setOpen(undefined)}
          />
        )
      }
    >
      {found.length === 0 ? (
        <EmptyState
          sentence={
            payees.length === 0
              ? "There are no payees yet. They come with the transactions."
              : "No payee has this name."
          }
        />
      ) : (
        <VirtualList
          label="Payees"
          items={found}
          keyOf={keyOf}
          selected={open}
          row={(payee) => (
            <Row
              columns="260px minmax(0, 1fr) auto"
              selected={payee.id === open}
              onOpen={() => setOpen(payee.id)}
            >
              <RowName>{payee.name}</RowName>
              <RowWords>
                {payee.hidden
                  ? "Hidden"
                  : payee.usual_category && `Usually ${payee.usual_category.name}`}
              </RowWords>
              <RowWords>{times(payee.uses)}</RowWords>
            </Row>
          )}
        />
      )}
    </Section>
  );
}

interface PayeeBandProps {
  readonly payee: SetupPayee;
  readonly payees: readonly SetupPayee[];
  readonly onClose: () => void;
}

function PayeeBand({ payee, payees, onClose }: PayeeBandProps) {
  const run = useWrite();
  const { id, name, hidden, uses } = payee;
  return (
    <Band label={name} onClose={onClose}>
      <div>
        <BandTitle title={name} words={times(uses)} />
        <Rename what="payee" id={id} name={name} />
      </div>
      <div>
        <Lead>In the suggestions</Lead>
        <Actions>
          <Button
            onClick={() =>
              run("manage_setup", { action: hidden ? "show" : "hide", what: "payee", target: id })
            }
          >
            {hidden ? "Show again" : "Hide"}
          </Button>
        </Actions>
        <Hint>A hidden payee keeps its transactions, and is not offered for a new one.</Hint>
      </div>
      <div>
        <Delete
          what="payee"
          id={id}
          label="Put its transactions with"
          others={payees}
          word={(into) => (into ? "Merge" : "Delete")}
          onDone={onClose}
        />
      </div>
    </Band>
  );
}
