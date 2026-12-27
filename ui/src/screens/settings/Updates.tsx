import { useEffect, useState } from "react";
import { Button } from "../../parts/Button";
import { Switch } from "../../parts/Fields";
import { GroupHeading } from "../../parts/GroupHeading";
import {
  type UpdateSettings,
  type UpdateState,
  type UpdatesShell,
  useUpdatesShell,
} from "../../updates/shell";
import { shownPercent, type UpdateActions, useUpdateActions } from "../../updates/updates";
import { Setting } from "./Section";

/** `27 December at 14:05`. */
function when(iso: string): string {
  const date = new Date(iso);
  const day = date.toLocaleDateString("en-GB", { day: "numeric", month: "long" });
  const time = date.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  return `${day} at ${time}`;
}

/** How it is with the updates, in a sentence. */
export function stateLine(state: UpdateState): string {
  switch (state.kind) {
    case "unsupported":
      return `This Kanz cannot update itself: ${state.reason}.`;
    case "disabled":
      return "Updates are off.";
    case "idle":
      return state.checkedAt === null
        ? "Not checked yet."
        : `Up to date. Checked on ${when(state.checkedAt)}.`;
    case "checking":
      return "Looking for a newer version…";
    case "available":
      return `Kanz ${state.version} is available.`;
    case "downloading":
      return `Downloading Kanz ${state.version}: ${shownPercent(state.percent)}%.`;
    case "ready":
      return `Kanz ${state.version} is downloaded.`;
    case "installing":
      return `Installing Kanz ${state.version}…`;
    case "error":
      return `Kanz ${state.version} could not be ${state.stage}ed: ${state.message}.`;
  }
}

interface NextProps {
  readonly state: UpdateState;
  readonly onCheck: () => void;
  readonly actions: UpdateActions;
}

/** One button, which does the next thing there is to do. */
function Next({ state, onCheck, actions }: NextProps) {
  switch (state.kind) {
    case "unsupported":
    case "disabled":
      return null;
    case "idle":
      return <Button onClick={onCheck}>Look for updates</Button>;
    case "checking":
      return <Button aria-disabled>Looking…</Button>;
    case "available":
      return <Button onClick={actions.download}>Download</Button>;
    case "downloading":
      return <Button aria-disabled>Downloading…</Button>;
    case "ready":
      return <Button onClick={actions.restart}>Restart to update</Button>;
    case "installing":
      return <Button aria-disabled>Installing…</Button>;
    case "error":
      return <Button onClick={actions.retry}>Try again</Button>;
  }
}

function UpdatesOf({ shell }: { readonly shell: UpdatesShell }) {
  const [about, setAbout] = useState<{ version: string; settings: UpdateSettings }>();
  const [state, setState] = useState<UpdateState>();
  const [wrong, setWrong] = useState("");
  const actions = useUpdateActions(shell);

  useEffect(() => {
    let isCurrent = true;
    let checkedAt: string | null = null;
    const stop = shell.onState((next) => {
      setState(next);
      // A failed check goes back to `idle` with the time of the one before it, and says why in its
      // answer, which can come first.
      const isAnswered = next.kind === "idle" ? next.checkedAt !== checkedAt : "version" in next;
      if (isAnswered) setWrong("");
      if (next.kind === "idle") checkedAt = next.checkedAt;
    });
    shell.read().then(
      (read) => isCurrent && setAbout(read),
      () => isCurrent && setWrong("The updates cannot be reached. Start Kanz again."),
    );
    return () => {
      isCurrent = false;
      stop();
    };
  }, [shell]);

  const check = async () => {
    setWrong("");
    try {
      const result = await shell.check();
      if (!result.ok) setWrong(`${result.message}.`);
    } catch {
      setWrong("The updates cannot be reached. Start Kanz again.");
    }
  };
  const turn = async (enabled: boolean) => {
    try {
      const settings = await shell.setEnabled(enabled);
      setAbout((before) => before && { ...before, settings });
    } catch {
      setWrong("This could not be saved.");
    }
  };

  const refused = state?.kind === "ready" ? actions.note : null;
  const words = wrong || refused || (state && stateLine(state));
  const isNeed = wrong !== "" || refused !== null || state?.kind === "error";
  // What went wrong has a line of its own, as it can be long.
  const told = <span role="status">{words}</span>;
  const settings = about?.settings;
  const canUpdate = state !== undefined && state.kind !== "unsupported";
  return (
    <>
      <GroupHeading name="Updates" />
      <ul>
        <Setting
          name={about ? `Kanz ${about.version}` : "Kanz"}
          words={isNeed ? undefined : told}
          more={isNeed ? told : undefined}
        >
          {state && <Next state={state} onCheck={check} actions={actions} />}
        </Setting>
        {canUpdate && settings && (
          <Setting
            name="Look by itself"
            words={
              settings.forcedOff
                ? "KANZ_UPDATES=off holds it off"
                : "Asks GitHub every four hours. Nothing about you or your budget is sent"
            }
          >
            <Switch
              label="Look for updates by itself"
              checked={settings.enabled}
              disabled={settings.forcedOff}
              onChange={turn}
            />
          </Setting>
        )}
      </ul>
    </>
  );
}

/** The version there is, and the next step to a newer one. Only in the desktop window. */
export function Updates() {
  const shell = useUpdatesShell();
  return shell && <UpdatesOf shell={shell} />;
}
