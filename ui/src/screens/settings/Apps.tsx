import { type FormEvent, useState } from "react";
import { Actions, Band, BandTitle, Hint, Lead } from "../../parts/Band";
import { Button, WordButton } from "../../parts/Button";
import { TextField } from "../../parts/Fields";
import { GroupHeading } from "../../parts/GroupHeading";
import { type Connection, type NewConnection, useAdmin, useStatus } from "../../store";
import { Section, Setting } from "./Section";

/** As the server names it. */
const ASSISTANT = "Assistant on this computer";

const used = ({ last_used, revoked }: Connection): string => {
  if (revoked) return `Revoked ${revoked.text}`;
  return last_used ? `Last used ${last_used.text}` : "Not used yet";
};

export function Apps() {
  const { data: status } = useStatus();
  const admin = useAdmin();
  const [adding, setAdding] = useState(false);

  const all = status?.connections ?? [];
  // The assistant has one line, whether it was connected once, again or never.
  const own = all.filter(({ name, kind }) => kind === "mcp" && name === ASSISTANT);
  const assistant = own.find((one) => !one.revoked) ?? own[0];
  const others = all.filter((one) => !own.includes(one));
  const revoke = (one: Connection) => (
    <Button
      aria-label={`Revoke ${one.name}`}
      onClick={() => admin("revoke_connection", { connection: one.id })}
    >
      Revoke
    </Button>
  );

  return (
    <Section id="apps" band={adding && <NewApp onClose={() => setAdding(false)} />}>
      {status && (
        <div className="settings">
          <GroupHeading
            name="Connected apps"
            action={<WordButton onClick={() => setAdding(true)}>Connect an app</WordButton>}
          />
          <ul>
            <Setting name={ASSISTANT} words={assistant ? used(assistant) : "Not connected"}>
              {assistant && !assistant.revoked ? (
                revoke(assistant)
              ) : (
                <Button
                  aria-label={`Connect ${ASSISTANT}`}
                  onClick={() => admin("connect_assistant", {})}
                >
                  Connect
                </Button>
              )}
            </Setting>
            {others.map((one) => (
              <Setting key={one.id} name={one.name} words={used(one)}>
                {!one.revoked && revoke(one)}
              </Setting>
            ))}
          </ul>
          <p className="settings-note">
            A connected app can read the budget and make the same changes you can. Its changes show
            in History like yours and can be undone.
          </p>
          <GroupHeading name="Limits for connected apps" />
          <ul>
            <Setting name="One change" words="The most money a single change can move">
              {status.limits.amount.text}
            </Setting>
            <Setting name="One bulk change" words="The most lines it can touch">
              {status.limits.lines}
            </Setting>
            <Setting name="One hour" words="The most changes">
              {status.limits.changes_an_hour}
            </Setting>
          </ul>
          <p className="settings-note">
            Limits are set in the configuration file on the server. A connected app can never change
            them, export everything or delete the budget.
          </p>
        </div>
      )}
    </Section>
  );
}

function NewApp({ onClose }: { readonly onClose: () => void }) {
  const admin = useAdmin();
  const [name, setName] = useState("");
  const [made, setMade] = useState<NewConnection>();
  const [copied, setCopied] = useState(false);

  const connect = async (event: FormEvent) => {
    event.preventDefault();
    setMade(await admin("add_connection", { name }));
  };
  const copy = async (token: string) => {
    await navigator.clipboard.writeText(token);
    setCopied(true);
  };

  return (
    <Band label="Connect an app" onClose={onClose}>
      <div>
        <BandTitle title={made?.name ?? "Connect an app"} />
        <Hint>It gets a token of its own, which you can revoke here.</Hint>
      </div>
      {made ? (
        <div>
          <Lead>Its token, shown this once</Lead>
          <code className="token">{made.token}</code>
          <Actions>
            <Button look="dark" autoFocus onClick={() => copy(made.token)}>
              {copied ? "Copied" : "Copy"}
            </Button>
            <Button look="quiet" onClick={onClose}>
              Done
            </Button>
          </Actions>
        </div>
      ) : (
        <form onSubmit={connect}>
          <TextField
            label="Name"
            placeholder="Spreadsheet script"
            value={name}
            onChange={setName}
            autoFocus
          />
          <Actions>
            <Button type="submit" look="dark" disabled={name.trim() === ""}>
              Connect
            </Button>
          </Actions>
        </form>
      )}
      <div />
    </Band>
  );
}
