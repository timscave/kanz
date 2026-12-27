import { useCallback, useMemo } from "react";
import { useSearchParams } from "react-router";
import { Button } from "../../parts/Button";
import { currencies } from "../../parts/currencies";
import { DATES, NUMBERS, WEEKDAYS } from "../../parts/formats";
import { GroupHeading } from "../../parts/GroupHeading";
import { Select, type SelectOption } from "../../parts/Select";
import {
  type UpdateSettingsInput,
  useAdmin,
  useSettings,
  useStatus,
  useSync,
  useWrite,
} from "../../store";
import { Connect } from "./Connect";
import { Disconnect } from "./Disconnect";
import { MainServer, type Open } from "./MainServer";
import { Section, Setting } from "./Section";
import { Updates } from "./Updates";

export function General() {
  const settings = useSettings();
  const { data: status } = useStatus();
  const sync = useSync();
  const [address, setAddress] = useSearchParams();
  const open = address.get("open");
  const onOpen = (form: Open) => setAddress({ open: form }, { replace: open !== null });
  const onClose = useCallback(() => setAddress({}, { replace: true }), [setAddress]);
  const run = useWrite();
  const admin = useAdmin();
  const known = useMemo(currencies, []);

  const pick = (
    name: string,
    field: "currency" | "numbers" | "dates" | "week_starts",
    options: readonly SelectOption[],
  ) => (
    <Setting name={name}>
      <Select
        look="bar"
        label={name}
        options={options}
        value={settings[field]}
        onChange={(id) => {
          if (id !== settings[field])
            run("update_settings", { [field]: id } as UpdateSettingsInput);
        }}
      />
    </Setting>
  );
  const checked = status?.checked;
  const isCopy = sync?.role === "copy";

  return (
    <Section
      id="general"
      band={
        open === "connect" ? (
          <Connect folder={status?.backups.folder} onClose={onClose} />
        ) : (
          open === "disconnect" && <Disconnect sync={sync} onClose={onClose} />
        )
      }
    >
      <div className="settings">
        <GroupHeading name="Formats" />
        <ul>
          {pick("Currency", "currency", known)}
          {pick("Numbers", "numbers", NUMBERS)}
          {pick("Dates", "dates", DATES)}
          {pick("Week starts on", "week_starts", WEEKDAYS)}
          <Setting name="Language">English</Setting>
        </ul>
        <MainServer sync={sync} status={status} open={open !== null} onOpen={onOpen} />
        <GroupHeading name="Your data" />
        <ul>
          <Setting name="Export" words="Everything, in one file">
            <a className="button plain" href="/v1/admin/export?format=json" download>
              JSON
            </a>
            <a className="button plain" href="/v1/admin/export?format=csv" download>
              CSV
            </a>
          </Setting>
          <Setting
            name="Check the books"
            tone={checked && !checked.fine ? "need" : undefined}
            words={status && (checked?.text ?? "Not checked yet")}
          >
            <Button onClick={() => admin("check_books", {})}>Check now</Button>
          </Setting>
          <Setting
            name="Backups"
            words={
              isCopy
                ? "Made on the main server"
                : status && sync && `One a day, the last ${status.backups.kept} are kept`
            }
          >
            {sync && !isCopy && (
              <Button onClick={() => admin("open_backups", {})}>Open the folder</Button>
            )}
          </Setting>
        </ul>
        <Updates />
      </div>
    </Section>
  );
}
