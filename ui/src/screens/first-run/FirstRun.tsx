import { type FormEvent, useMemo, useState } from "react";
import { Button } from "../../parts/Button";
import { currencies } from "../../parts/currencies";
import { Actions } from "../../parts/Details";
import { AmountField, TextField } from "../../parts/Fields";
import { DATES, NUMBERS } from "../../parts/formats";
import { GroupHeading } from "../../parts/GroupHeading";
import { Mark } from "../../parts/Mark";
import { Select } from "../../parts/Select";
import {
  type DateFormat,
  type NumberFormat,
  type Problem,
  type StartBudgetInput,
  usePreview,
  useUnsaved,
  useWrite,
} from "../../store";
import { ConnectFirst } from "./ConnectFirst";
import "./FirstRun.css";

const sentence = ({ message, next }: Problem) => (next ? `${message} ${next}` : message);

/**
 * In place of the whole app while there is no budget: the formats, one account, and it starts. A person
 * who has a budget on a main server connects from here, and starts none.
 */
export function FirstRun() {
  /** `back` is the form to start one again, after the one to connect was left. */
  const [at, setAt] = useState<"start" | "connect" | "back">("start");
  const [currency, setCurrency] = useState("MAD");
  const [numbers, setNumbers] = useState<NumberFormat>("1 234.56");
  const [dates, setDates] = useState<DateFormat>("15 Dec 2026");
  const [name, setName] = useState("Current account");
  const [balance, setBalance] = useState("");
  /** What is missing is told after the first try, and not while the fields are being filled. */
  const [tried, setTried] = useState(false);
  const [refused, setRefused] = useState<Problem>();
  const run = useWrite();
  const known = useMemo(currencies, []);
  useUnsaved(at !== "connect" && balance.trim() !== "");

  const unfilled: StartBudgetInput = { currency, numbers, dates, account: { name } };
  const input: StartBudgetInput = balance.trim()
    ? { ...unfilled, account: { name, balance } }
    : unfilled;
  // Without the amount, what is wrong can only be the name.
  const aboutName = usePreview("start_budget", unfilled).problem;
  const aboutAll = usePreview("start_budget", input).problem;
  const aboutBalance = aboutName ? undefined : aboutAll;

  const start = async (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    if (aboutAll) return;
    setRefused(undefined);
    const { problem } = await run("start_budget", input, { quiet: true });
    // Once it is started, the app is here in place of this screen.
    if (problem) setRefused(problem);
  };

  return (
    <div className="first-run">
      <aside>
        <div className="brand">
          <Mark />
          Kanz
        </div>
      </aside>
      <main>
        {at === "connect" ? (
          <ConnectFirst onLeave={() => setAt("back")} />
        ) : (
          <>
            <h1>Set up your budget</h1>
            <p>Three choices and one account. Everything here can be changed later in Settings.</p>
            <form onSubmit={start} noValidate>
              <GroupHeading name="Formats" />
              <Select
                look="row"
                label="Currency"
                options={known}
                value={currency}
                onChange={(id) => setCurrency(String(id))}
              />
              <Select
                look="row"
                label="Numbers"
                options={NUMBERS}
                value={numbers}
                onChange={(id) => setNumbers(id as NumberFormat)}
              />
              <Select
                look="row"
                label="Dates"
                options={DATES}
                value={dates}
                onChange={(id) => setDates(id as DateFormat)}
              />
              <GroupHeading name="Your first account" />
              <TextField
                look="row"
                label="Name"
                value={name}
                onChange={setName}
                autoFocus={at === "start"}
                error={tried && aboutName ? sentence(aboutName) : undefined}
              />
              <AmountField
                look="row"
                label="What is in it today"
                value={balance}
                unit={currency}
                onChange={setBalance}
                error={tried && aboutBalance ? sentence(aboutBalance) : undefined}
              />
              <Actions>
                <Button type="submit" look="main">
                  Start budgeting
                </Button>
                <Button autoFocus={at === "back"} onClick={() => setAt("connect")}>
                  My budget is on another computer
                </Button>
              </Actions>
              {refused && <p role="alert">{sentence(refused)}</p>}
            </form>
          </>
        )}
      </main>
    </div>
  );
}
