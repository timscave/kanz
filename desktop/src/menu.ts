/**
 * The menu is never drawn and is here for its shortcuts. It has no Edit menu: Chromium copies and
 * pastes without one, and its Undo would take Ctrl Z and Ctrl Shift Z from the page.
 */
import type { MenuItemConstructorOptions } from "electron";

export function menu(development: boolean): MenuItemConstructorOptions[] {
  return [
    { label: "File", submenu: [{ role: "close" }, { role: "quit", accelerator: "Ctrl+Q" }] },
    {
      label: "View",
      submenu: [
        { role: "resetZoom" },
        { role: "zoomIn" },
        // The same key without Shift.
        {
          role: "zoomIn",
          accelerator: "Ctrl+=",
          visible: false,
          acceleratorWorksWhenHidden: true,
        },
        { role: "zoomOut" },
        { role: "togglefullscreen" },
        ...(development
          ? ([{ role: "reload" }, { role: "toggleDevTools" }] as MenuItemConstructorOptions[])
          : []),
      ],
    },
  ];
}
