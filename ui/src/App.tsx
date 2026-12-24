import type { ComponentProps, ReactNode } from "react";
import { RouterProvider } from "react-router";
import { EMPTY_FRAME, FrameContext, type FrameData } from "./frame/FrameData";

interface AppProps {
  readonly router: ComponentProps<typeof RouterProvider>["router"];
  readonly frame?: FrameData;
}

export function App({ router, frame = EMPTY_FRAME }: AppProps): ReactNode {
  return (
    <FrameContext value={frame}>
      <RouterProvider router={router} />
    </FrameContext>
  );
}
