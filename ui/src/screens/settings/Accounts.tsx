import { useState } from "react";
import { useNavigate } from "react-router";
import { accountAt } from "../../frame/addresses";
import { useFrame } from "../../frame/FrameData";
import { Button } from "../../parts/Button";
import { Actions, Hint, Lead } from "../../parts/Details";
import { EmptyState } from "../../parts/EmptyState";
import { List } from "../../parts/List";
import { Row, RowFigure, RowName, RowWords } from "../../parts/Row";
import { type AccountKind, type AccountView, useRead } from "../../store";
import { Delete, Edit, Moves } from "./Edit";
import { Section } from "./Section";
import { useAtOnce } from "./useAtOnce";

const KINDS: Readonly<Record<AccountKind, string>> = {
  cash: "Cash",
  current: "Current account",
  savings: "Savings",
  loan: "Loan",
};

/** What kind it is, unless its name says so already. */
function about({ name, kind, loan, closed }: AccountView): string | undefined {
  if (closed) return "Closed";
  const words = loan === "lent" ? "Lent" : KINDS[kind];
  return words === name ? undefined : words;
}

export function Accounts() {
  const { data: setup } = useRead("get_setup", {});
  const { onAddAccount } = useFrame();
  const [open, setOpen] = useState<number>();
  const accounts = setup?.accounts ?? [];
  const at = accounts.findIndex((account) => account.id === open);
  const opened = accounts[at];

  return (
    <Section id="accounts" actions={<Button onClick={onAddAccount}>Add account</Button>}>
      {accounts.length === 0 ? (
        <EmptyState
          sentence="There are no accounts yet."
          action={{ name: "Add account", onClick: onAddAccount }}
        />
      ) : (
        <List label="Accounts" className="settings-accounts">
          {accounts.map((account) => (
            <Row
              key={account.id}
              columns="260px minmax(0, 1fr) auto"
              selected={account.id === open}
              onOpen={() => setOpen(account.id)}
            >
              <RowName>{account.name}</RowName>
              <RowWords>{about(account)}</RowWords>
              <RowFigure tone={account.balance.milli < 0 ? "debt" : undefined}>
                {account.balance.text}
              </RowFigure>
            </Row>
          ))}
        </List>
      )}
      {opened && (
        <AccountModal
          key={opened.id}
          account={opened}
          at={at}
          count={accounts.length}
          onClose={() => setOpen(undefined)}
        />
      )}
    </Section>
  );
}

interface AccountModalProps {
  readonly account: AccountView;
  readonly at: number;
  readonly count: number;
  readonly onClose: () => void;
}

function AccountModal({ account, at, count, onClose }: AccountModalProps) {
  const atOnce = useAtOnce();
  const navigate = useNavigate();
  const [hasClosed, setHasClosed] = useState(false);
  const { id, name, closed, balance } = account;
  const one = { what: "account", id, atOnce } as const;
  return (
    <Edit {...one} name={name} about={[["Balance", balance.text]]} onClose={onClose}>
      <section>
        <Lead>Its place in the list</Lead>
        <Actions>
          <Moves {...one} at={at} count={count} />
          <Button look="minor" icon="arrow" onClick={() => navigate(accountAt(id))}>
            Open the account
          </Button>
        </Actions>
      </section>
      <section>
        <Actions>
          <Button
            onClick={() => {
              setHasClosed(!closed);
              atOnce.run({ action: closed ? "reopen" : "close", what: "account", target: id });
            }}
          >
            {closed ? "Reopen the account" : "Close the account"}
          </Button>
        </Actions>
        {closed && hasClosed && (
          <Hint>A closed account keeps its history. One without transactions can be deleted.</Hint>
        )}
        <Delete {...one} onDone={onClose} />
      </section>
    </Edit>
  );
}
