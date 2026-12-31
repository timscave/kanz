import { useState } from "react";
import { useNavigate } from "react-router";
import { accountAt } from "../../frame/addresses";
import { useFrame } from "../../frame/FrameData";
import { Actions, Band, BandTitle, Hint, Lead } from "../../parts/Band";
import { Button } from "../../parts/Button";
import { EmptyState } from "../../parts/EmptyState";
import { List } from "../../parts/List";
import { Row, RowFigure, RowName, RowWords } from "../../parts/Row";
import { type AccountKind, type AccountView, useRead, useWrite } from "../../store";
import { Delete, Rename } from "./Edit";
import { Section } from "./Section";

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
    <Section
      id="accounts"
      actions={<Button onClick={onAddAccount}>Add account</Button>}
      band={
        opened && (
          <AccountBand
            key={opened.id}
            account={opened}
            at={at}
            count={accounts.length}
            onClose={() => setOpen(undefined)}
          />
        )
      }
    >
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
    </Section>
  );
}

interface AccountBandProps {
  readonly account: AccountView;
  readonly at: number;
  readonly count: number;
  readonly onClose: () => void;
}

function AccountBand({ account, at, count, onClose }: AccountBandProps) {
  const run = useWrite();
  const navigate = useNavigate();
  const { id, name, closed } = account;
  const move = (position: number) =>
    run("manage_setup", { action: "move", what: "account", target: id, position });
  return (
    <Band label={name} onClose={onClose}>
      <div>
        <BandTitle title={name} figure={account.balance.text} />
        <Rename what="account" id={id} name={name} />
      </div>
      <div>
        <Lead>Its place in the list</Lead>
        <Actions>
          <Button disabled={at === 0} onClick={() => move(at - 1)}>
            Move up
          </Button>
          <Button disabled={at === count - 1} onClick={() => move(at + 1)}>
            Move down
          </Button>
          <Button look="minor" icon="arrow" onClick={() => navigate(accountAt(id))}>
            Open the account
          </Button>
        </Actions>
      </div>
      <div>
        <Actions>
          <Button
            onClick={() =>
              run("manage_setup", {
                action: closed ? "reopen" : "close",
                what: "account",
                target: id,
              })
            }
          >
            {closed ? "Reopen" : "Close"}
          </Button>
        </Actions>
        <Hint>A closed account keeps its history. One without transactions can be deleted.</Hint>
        <Delete what="account" id={id} label="" onDone={onClose} />
      </div>
    </Band>
  );
}
