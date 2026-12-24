import type { ComponentProps, ReactNode } from "react";
import { RouterProvider } from "react-router";
import { FrameContext } from "./frame/FrameData";
import { FirstRun } from "./screens/first-run/FirstRun";
import { useSettings } from "./store";
import { StoreContext } from "./store/context";
import type { Store } from "./store/Store";
import { useFrameData } from "./store/useFrameData";

interface AppProps {
  readonly router: ComponentProps<typeof RouterProvider>["router"];
  readonly store: Store;
}

export function App({ router, store }: AppProps): ReactNode {
  return (
    <StoreContext value={store}>
      <Budget router={router} />
    </StoreContext>
  );
}

function Budget({ router }: Pick<AppProps, "router">) {
  return useSettings().started ? <Framed router={router} /> : <FirstRun />;
}

function Framed({ router }: Pick<AppProps, "router">) {
  return (
    <FrameContext value={useFrameData()}>
      <RouterProvider router={router} />
    </FrameContext>
  );
}
