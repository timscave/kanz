import {
  type FocusEvent,
  type ReactNode,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { flushSync } from "react-dom";
import { Link } from "react-router";
import { classes } from "../parts/classes";
import { Icon, type IconName } from "../parts/Icon";
import { Mark } from "../parts/Mark";
import { UpdateButton } from "../updates/UpdateButton";
import { accountAt, isAt, SCREENS, settingsAt } from "./addresses";
import { useFrame } from "./FrameData";
import { useKeys } from "./keys";
import { SyncStatus } from "./SyncStatus";
import "./Sidebar.css";

/**
 * The screens, the accounts and Settings. In a narrow window it is a strip of icons, and its button
 * Accounts opens the whole of it over the page. `path` is the address of what the page shows.
 */
export function Sidebar({ path }: { readonly path: string }) {
  const { accounts, toDo, sync, conflicts, onSearch, onAddAccount } = useFrame();
  const sidebar = useRef<HTMLDivElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const [isOpen, setIsOpen] = useState(false);

  useLayoutEffect(() => {
    if (!isOpen) return;
    const accountsIn = sidebar.current?.querySelector(".accounts");
    const first = accountsIn?.querySelector<HTMLElement>("[aria-current], a, button");
    first?.focus();
  }, [isOpen]);

  /** The focus goes back to the button before anything else is done, so that it is never lost. */
  const close = () => {
    if (!isOpen) return;
    flushSync(() => setIsOpen(false));
    opener.current?.focus();
  };
  const onBlur = ({ relatedTarget }: FocusEvent) => {
    if (relatedTarget && !sidebar.current?.contains(relatedTarget)) setIsOpen(false);
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: it only sees the focus leave
    <div ref={sidebar} className={classes("sidebar", isOpen && "open")} onBlur={onBlur}>
      {isOpen && <WhileOpen sidebar={sidebar} onClose={close} />}
      <div className="brand">
        <Mark />
        <span className="place-name">Kanz</span>
      </div>
      <button
        type="button"
        className="find"
        aria-keyshortcuts="Control+K"
        onClick={() => {
          close();
          onSearch();
        }}
      >
        <Icon name="search" size={16} />
        <span className="place-name">Search</span>
        <kbd>Ctrl K</kbd>
      </button>
      <nav aria-label="Screens" className="screens">
        {SCREENS.map(({ name, at, icon }) => (
          <Place key={at} at={at} icon={icon} path={path} name={name} onGo={close}>
            {at === "/" && toDo > 0 && (
              <b>
                {toDo}
                <span className="unseen"> to do</span>
              </b>
            )}
          </Place>
        ))}
      </nav>
      <button
        ref={opener}
        type="button"
        className="place sidebar-opener"
        aria-expanded={isOpen}
        aria-current={path.startsWith("/accounts/") ? "true" : undefined}
        onClick={() => setIsOpen(true)}
      >
        <Icon name="bank" />
        <span className="place-name">Accounts</span>
      </button>
      <h2 className="sidebar-title">Accounts</h2>
      <nav aria-label="Accounts" className="accounts">
        {accounts.map(({ id, name, balance }) => (
          <Link
            key={id}
            to={accountAt(id)}
            aria-current={isAt(path, accountAt(id)) ? "page" : undefined}
            onClick={close}
          >
            <span className="account-name">{name}</span>{" "}
            <span className={balance.milli < 0 ? "account-debt" : "account-balance"}>
              {balance.text}
            </span>
          </Link>
        ))}
        <button
          type="button"
          onClick={() => {
            close();
            onAddAccount();
          }}
        >
          <Icon name="plus" size={14} />
          Add account
        </button>
      </nav>
      <nav aria-label="Settings" className="settings-place">
        <SyncStatus sync={sync} conflicts={conflicts} path={path} onGo={close} />
        <div className="settings-line">
          <Place at={settingsAt()} icon="settings" path={path} name="Settings" onGo={close} />
          <UpdateButton />
        </div>
      </nav>
    </div>
  );
}

/** Esc and a press outside of it close the sidebar that is open over the page. */
function WhileOpen(props: {
  readonly sidebar: RefObject<HTMLElement | null>;
  readonly onClose: () => void;
}) {
  const { sidebar, onClose } = props;
  useKeys({ close: onClose });
  const latest = useRef(onClose);
  useEffect(() => {
    latest.current = onClose;
  });
  useEffect(() => {
    const onPress = ({ target }: PointerEvent) => {
      if (target instanceof Node && !sidebar.current?.contains(target)) latest.current();
    };
    document.addEventListener("pointerdown", onPress);
    return () => document.removeEventListener("pointerdown", onPress);
  }, [sidebar]);
  return null;
}

interface PlaceProps {
  readonly at: string;
  readonly icon: IconName;
  readonly path: string;
  readonly name: string;
  readonly onGo: () => void;
  readonly children?: ReactNode;
}

function Place({ at, icon, path, name, onGo, children }: PlaceProps) {
  return (
    <Link
      to={at}
      className="place"
      aria-current={isAt(path, at) ? "page" : undefined}
      onClick={onGo}
    >
      <Icon name={icon} />
      <span className="place-name">{name}</span>
      {children}
    </Link>
  );
}
