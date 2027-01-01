// A window without anything of our desktop app in it, which stands for the browser of a phone.
const { app, BrowserWindow } = require("electron");
app.setPath("userData", process.env.ADE_USER_DATA);
// Nobody has to see it, and it must not take the keyboard from whoever works here.
if (process.platform === "darwin") app.setActivationPolicy("accessory");
app.on("window-all-closed", () => app.quit());
void app.whenReady().then(() => {
  // Linux never draws a hidden window, so there it is shown, on a virtual screen.
  // Without the last option, Chromium slows a window down that is behind another one.
  const window = new BrowserWindow({ width: 430, height: 940, useContentSize: true, show: process.platform === "linux", webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, backgroundThrottling: false } });
  void window.loadURL("about:blank");
});
