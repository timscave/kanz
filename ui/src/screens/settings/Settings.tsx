import { useParams } from "react-router";
import { Accounts } from "./Accounts";
import { Apps } from "./Apps";
import { Categories } from "./Categories";
import { General } from "./General";
import type { SectionId } from "./Section";

const SECTIONS: Readonly<Record<SectionId, () => React.ReactNode>> = {
  general: General,
  categories: Categories,
  accounts: Accounts,
  apps: Apps,
};

export function Settings() {
  const { section = "general" } = useParams();
  const Shown = SECTIONS[section as SectionId] ?? General;
  return <Shown />;
}
