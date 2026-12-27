import type { RouteObject } from "react-router";
import { Frame } from "./frame/Frame";
import { ScreenError } from "./frame/ScreenError";
import { Home } from "./screens/home/Home";

/** The gallery is for working on the page: a build for use leaves it out. */
const gallery: RouteObject[] =
  import.meta.env.DEV || import.meta.env.MODE === "mock"
    ? [
        {
          path: "/gallery/:scene?",
          lazy: async () => ({ Component: (await import("./gallery/Gallery")).Gallery }),
        },
      ]
    : [];

/** The app opens on Home. The other screens are loaded when they are opened. */
export const routes: RouteObject[] = [
  {
    element: <Frame />,
    HydrateFallback: () => null,
    children: [
      {
        errorElement: <ScreenError />,
        children: [
          { index: true, element: <Home /> },
          {
            path: "budget/:month?",
            lazy: async () => ({ Component: (await import("./screens/budget/Budget")).Budget }),
          },
          {
            path: "spending",
            lazy: async () => ({
              Component: (await import("./screens/spending/Spending")).Spending,
            }),
          },
          {
            path: "goals",
            lazy: async () => ({ Component: (await import("./screens/goals/Goals")).Goals }),
          },
          {
            path: "reports",
            lazy: async () => ({ Component: (await import("./screens/reports/Reports")).Reports }),
          },
          {
            path: "history",
            lazy: async () => ({ Component: (await import("./screens/history/History")).History }),
          },
          {
            path: "conflicts",
            lazy: async () => ({
              Component: (await import("./screens/conflicts/Conflicts")).Conflicts,
            }),
          },
          {
            path: "accounts/:id",
            lazy: async () => ({ Component: (await import("./screens/account/Account")).Account }),
          },
          {
            path: "settings/:section?",
            lazy: async () => ({
              Component: (await import("./screens/settings/Settings")).Settings,
            }),
          },
          { path: "*", element: <Home /> },
        ],
      },
    ],
  },
  ...gallery,
];
