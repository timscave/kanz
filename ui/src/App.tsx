import { type ComponentProps, type ReactNode, useLayoutEffect, useRef } from "react";
import { RouterProvider } from "react-router";
import { FrameContext } from "./frame/FrameData";
import { FirstRun } from "./screens/first-run/FirstRun";
import { useSettings } from "./store";
import { StoreContext, useFromStore } from "./store/context";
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

/**
 * With another history the budget is another one, and a number may stand for another record (R52). So
 * everything that is open closes, and an address that names a record is left.
 */
function Budget({ router }: Pick<AppProps, "router">) {
  const { started } = useSettings();
  const history = useFromStore((store) => store.status().history);
  const shown = useRef(history);
  useLayoutEffect(() => {
    if (shown.current === history) return;
    shown.current = history;
    const { pathname, search } = router.state.location;
    const place = pathname.startsWith("/accounts/") ? "/" : pathname;
    if (search || place !== pathname) router.navigate(place, { replace: true });
  }, [history, router]);
  return started ? <Framed key={history} router={router} /> : <FirstRun key={history} />;
}

function Framed({ router }: Pick<AppProps, "router">) {
  return (
    <FrameContext value={useFrameData()}>
      <RouterProvider router={router} />
    </FrameContext>
  );
}
