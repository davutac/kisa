import { Menu } from "electron";
import type { MenuItemConstructorOptions } from "electron";

// Electron's default View menu uses both reply shortcuts for reloading.
// Suppressing reload in before-input-event would also block the renderer.
export const installApplicationMenu = (development: boolean) => {
  const view: MenuItemConstructorOptions[] = [];

  if (development) {
    view.push(
      { role: "toggleDevTools", accelerator: "F12" },
      { type: "separator" }
    );
  }

  view.push(
    { role: "resetZoom" },
    { role: "zoomIn" },
    { role: "zoomOut" },
    { type: "separator" },
    { role: "togglefullscreen" }
  );

  const menu: MenuItemConstructorOptions[] = [
    { role: "fileMenu" },
    { role: "editMenu" },
    { role: "viewMenu", submenu: view },
    { role: "windowMenu" },
  ];

  if (process.platform === "darwin") {
    menu.unshift({ role: "appMenu" });
  }

  Menu.setApplicationMenu(Menu.buildFromTemplate(menu));
};
