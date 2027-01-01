import { type ComponentProps, type ReactNode, useLayoutEffect, useRef } from "react";
import { RouterProvider } from "react-router/dom";
import { FrameContext } from "./frame/FrameData";
import { Notice } from "./parts/Notice";
import { FirstRun } from "./screens/first-run/FirstRun";
import { NoBudget } from "./screens/no-budget/NoBudget";
import { useSettings } from "./store";
import { StoreContext, useFromStore, useStore } from "./store/context";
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
  const missing = useFromStore((store) => store.missing());
  const shown = useRef(history);
  useLayoutEffect(() => {
    if (shown.current === history) return;
    shown.current = history;
    const { pathname, search } = router.state.location;
    const place = pathname.startsWith("/accounts/") ? "/" : pathname;
    if (search || place !== pathname) router.navigate(place, { replace: true });
  }, [history, router]);
  // What is in memory may be of a file that is not there any more.
  if (missing) return <NoBudget problem={missing} />;
  if (started) return <Framed key={history} router={router} />;
  return (
    <>
      <FirstRun key={history} />
      <Told />
    </>
  );
}

/** The notice, where there is no frame around the screen. */
function Told() {
  const { dismissNotice } = useStore();
  const notice = useFromStore((store) => store.notice());
  if (!notice) return null;
  const { id, text, refused, undo } = notice;
  return <Notice key={id} did={text} refused={refused} onUndo={undo} onDismiss={dismissNotice} />;
}

function Framed({ router }: Pick<AppProps, "router">) {
  return (
    <FrameContext value={useFrameData()}>
      <RouterProvider router={router} />
    </FrameContext>
  );
}
