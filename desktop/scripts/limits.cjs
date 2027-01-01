/*
 * Electron loads this before the app, after what Playwright has it load. Playwright turns off the limit
 * that Chromium has on changes of the address, and a person has it.
 */
require("electron").app.commandLine.removeSwitch("disable-ipc-flooding-protection");
