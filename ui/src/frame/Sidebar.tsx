import type { ReactNode } from "react";
import { Link } from "react-router";
import { Icon, type IconName } from "../parts/Icon";
import { Mark } from "../parts/Mark";
import { accountAt, isAt, SCREENS, settingsAt } from "./addresses";
import { useFrame } from "./FrameData";
import { SyncStatus } from "./SyncStatus";
import "./Sidebar.css";

/** `path` is the address of what the page shows. */
export function Sidebar({ path }: { readonly path: string }) {
  const { accounts, toDo, sync, conflicts, onSearch, onAddAccount } = useFrame();
  return (
    <div className="sidebar">
      <div className="brand">
        <Mark />
        Kanz
      </div>
      <button type="button" className="find" aria-keyshortcuts="Control+K" onClick={onSearch}>
        <Icon name="search" size={16} />
        Search
        <kbd>Ctrl K</kbd>
      </button>
      <nav aria-label="Screens" className="screens">
        {SCREENS.map(({ name, at, icon }) => (
          <Place key={at} at={at} icon={icon} path={path}>
            {name}
            {at === "/" && toDo > 0 && (
              <b>
                {toDo}
                <span className="unseen"> to do</span>
              </b>
            )}
          </Place>
        ))}
      </nav>
      <h2 className="sidebar-title">Accounts</h2>
      <nav aria-label="Accounts" className="accounts">
        {accounts.map(({ id, name, balance }) => (
          <Link
            key={id}
            to={accountAt(id)}
            aria-current={isAt(path, accountAt(id)) ? "page" : undefined}
          >
            <span className="account-name">{name}</span>{" "}
            <span className={balance.milli < 0 ? "account-debt" : "account-balance"}>
              {balance.text}
            </span>
          </Link>
        ))}
        <button type="button" onClick={onAddAccount}>
          <Icon name="plus" size={14} />
          Add account
        </button>
      </nav>
      <nav aria-label="Settings" className="settings-place">
        <SyncStatus sync={sync} conflicts={conflicts} path={path} />
        <Place at={settingsAt()} icon="settings" path={path}>
          Settings
        </Place>
      </nav>
    </div>
  );
}

interface PlaceProps {
  readonly at: string;
  readonly icon: IconName;
  readonly path: string;
  readonly children: ReactNode;
}

function Place({ at, icon, path, children }: PlaceProps) {
  return (
    <Link to={at} className="place" aria-current={isAt(path, at) ? "page" : undefined}>
      <Icon name={icon} />
      {children}
    </Link>
  );
}
