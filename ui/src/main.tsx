import "./styles/fonts.css";
import "./styles/tokens.css";
import "./styles/base.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createHashRouter } from "react-router";
import rules from "../wasm/kanz.wasm?url";
import { App } from "./App";
import { writeAddressAtRest } from "./frame/addressAtRest";
import { EmptyState } from "./parts/EmptyState";
import { routes } from "./routes";
import { NoBudget } from "./screens/no-budget/NoBudget";
import { openStore } from "./store/open";
import type { Store } from "./store/Store";
import { httpServer } from "./store/server";

/** After this long without a budget the page says what it waits for. */
const PATIENCE = 1500;

const element = document.getElementById("root");
if (!element) throw new Error("index.html has no #root element");
const root = createRoot(element);
const waiting = setTimeout(
  () => root.render(<EmptyState sentence="Waiting for the budget. Is Kanz running?" />),
  PATIENCE,
);

/** `npm run dev:mock` shows the sample budget. A build for use leaves it out. */
async function open(): Promise<Store> {
  if (import.meta.env.MODE === "mock") return (await import("./mock/open")).openMock();
  return openStore(httpServer, rules, (problem) => {
    clearTimeout(waiting);
    root.render(<NoBudget problem={problem} />);
  });
}

// The fonts are in the bundle. With them there first, nothing moves after the first drawing.
const faces = [
  ...[400, 500, 600].map((weight) => `${weight} 16px "Barlow"`),
  ...[400, 500, 600, 700].map((weight) => `${weight} 16px "Barlow Semi Condensed"`),
].map((face) => document.fonts.load(face));
const [store] = await Promise.all([open(), ...faces]);
clearTimeout(waiting);
writeAddressAtRest(window);
root.render(
  <StrictMode>
    <App router={createHashRouter(routes)} store={store} />
  </StrictMode>,
);
