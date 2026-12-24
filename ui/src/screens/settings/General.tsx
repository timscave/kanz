import { useMemo } from "react";
import { Button } from "../../parts/Button";
import { currencies } from "../../parts/currencies";
import { DATES, NUMBERS, WEEKDAYS } from "../../parts/formats";
import { GroupHeading } from "../../parts/GroupHeading";
import { Select, type SelectOption } from "../../parts/Select";
import { type UpdateSettingsInput, useAdmin, useSettings, useStatus, useWrite } from "../../store";
import { Section, Setting } from "./Section";

export function General() {
  const settings = useSettings();
  const { data: status } = useStatus();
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

  return (
    <Section id="general">
      <div className="settings">
        <GroupHeading name="Formats" />
        <ul>
          {pick("Currency", "currency", known)}
          {pick("Numbers", "numbers", NUMBERS)}
          {pick("Dates", "dates", DATES)}
          {pick("Week starts on", "week_starts", WEEKDAYS)}
          <Setting name="Language">English</Setting>
        </ul>
        <GroupHeading name="Where the budget lives" />
        <ul>
          <Setting name="This computer" words={status && `Running, version ${status.version}`} />
        </ul>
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
            words={status && `One a day, the last ${status.backups.kept} are kept`}
          >
            <Button onClick={() => admin("open_backups", {})}>Open the folder</Button>
          </Setting>
        </ul>
      </div>
    </Section>
  );
}
