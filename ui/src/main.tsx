import "./styles/fonts.css";
import "./styles/tokens.css";
import "./styles/base.css";
import { type ReactNode, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createHashRouter } from "react-router";
import { App } from "./App";
import { routes } from "./routes";

/** `npm run dev:mock` shows the sample budget. A build for use leaves it out. */
async function app(): Promise<ReactNode> {
  const router = createHashRouter(routes);
  if (import.meta.env.MODE !== "mock") return <App router={router} />;
  const { MockApp } = await import("./mock/MockApp");
  return <MockApp router={router} />;
}

const root = document.getElementById("root");
if (!root) throw new Error("index.html has no #root element");
// The font is in the bundle. With it there first, nothing moves after the first drawing.
const weights = [400, 500, 600, 700].map((weight) =>
  document.fonts.load(`${weight} 16px "Barlow Semi Condensed"`),
);
const [page] = await Promise.all([app(), ...weights]);
createRoot(root).render(<StrictMode>{page}</StrictMode>);
