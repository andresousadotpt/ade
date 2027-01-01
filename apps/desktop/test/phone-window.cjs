// A window without anything of our desktop app in it, which stands for the browser of a phone.
const { app, BrowserWindow } = require("electron");
app.setPath("userData", process.env.ADE_USER_DATA);
app.on("window-all-closed", () => app.quit());
void app.whenReady().then(() => {
  // Without this, Chromium slows a window down that is behind another one.
  const window = new BrowserWindow({ width: 430, height: 940, useContentSize: true, webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, backgroundThrottling: false } });
  void window.loadURL("about:blank");
});
