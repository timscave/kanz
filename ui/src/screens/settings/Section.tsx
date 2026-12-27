import type { ReactNode } from "react";
import { useNavigate } from "react-router";
import { settingsAt } from "../../frame/addresses";
import { Page, PageHeader } from "../../frame/Page";
import { Bar, Filters } from "../../parts/Bar";
import { classes } from "../../parts/classes";
import "./Settings.css";

export type SectionId = "general" | "categories" | "accounts" | "apps";
const SECTIONS: readonly { readonly id: SectionId; readonly name: string }[] = [
  { id: "general", name: "General" },
  { id: "categories", name: "Groups and categories" },
  { id: "accounts", name: "Accounts" },
  { id: "apps", name: "Connected apps" },
];

interface SectionProps {
  readonly id: SectionId;
  /** Fields and buttons on the right of the bar. */
  readonly actions?: ReactNode;
  readonly band?: ReactNode;
  readonly children: ReactNode;
}

/** One section of Settings, under the words that go to the others. */
export function Section({ id, actions, band, children }: SectionProps) {
  const navigate = useNavigate();
  return (
    <Page band={band}>
      <PageHeader title="Settings" />
      <Bar actions={actions}>
        <Filters
          label="Settings"
          options={SECTIONS}
          value={id}
          onChange={(to) => navigate(settingsAt(to === "general" ? undefined : to))}
        />
      </Bar>
      {children}
    </Page>
  );
}

interface SettingProps {
  readonly name: string;
  /** What there is to know about it, in smaller type. */
  readonly words?: ReactNode;
  /** `need` when something is wrong. */
  readonly tone?: "need";
  /** A line of its own under them: what to do about it. */
  readonly more?: ReactNode;
  /** Its value, or what changes it. */
  readonly children?: ReactNode;
}

/** A line of a list of settings. */
export function Setting({ name, words, tone, more, children }: SettingProps) {
  return (
    <li className={classes("setting", more !== undefined && "tall")}>
      <span>{name}</span>
      <span className={classes("setting-words", tone)}>{words}</span>
      <span className="setting-value">{children}</span>
      {more !== undefined && <span className="setting-more">{more}</span>}
    </li>
  );
}
