import rules from "../../wasm/kanz-mock.wasm?url";
import { compile } from "../store/rules";
import { NO_BUDGET } from "./empty";
import { sampleStore } from "./sample";

/** The sample budget, or at `/?new` one that was not started. */
export const openMock = async () => {
  const isNew = window.location.search === "?new";
  const sample = isNew ? { start: NO_BUDGET, transactions: [], changes: [] } : undefined;
  return (await sampleStore(await compile(rules), sample)).store;
};
