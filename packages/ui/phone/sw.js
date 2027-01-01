// The service worker of the phone app. vite.phone.config.ts fills in the version and the files.
// It keeps the app's own files, so that the app opens without the computer, and shows notifications.
// No answer of the server goes through it or is kept in it.

const VERSION = "__VERSION__";
/** The names of the files, and nothing else. */
const FILES = new Set(JSON.parse("__FILES__"));
const PREFIX = "ade-app-";
const CACHE = PREFIX + VERSION;

self.addEventListener("install", (event) => {
  // All of them or none. Past the browser's own cache, so that they belong together.
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll([...FILES].map((path) => new Request(path, { cache: "reload" })))));
});

self.addEventListener("activate", (event) => {
  const old = (name) => name.startsWith(PREFIX) && name !== CACHE;
  event.waitUntil(caches.keys().then((names) => Promise.all(names.filter(old).map((name) => caches.delete(name)))).then(() => self.clients.claim()));
});

self.addEventListener("fetch", (event) => {
  const { request } = event;
  const { origin, pathname } = new URL(request.url);
  const path = pathname === "/" ? "/index.html" : pathname;
  if (request.method !== "GET" || origin !== self.location.origin || !FILES.has(path)) return;
  event.respondWith(caches.open(CACHE).then((cache) => cache.match(path)).then((found) => found ?? fetch(request)));
});

// The page says when nobody looks at it.
self.addEventListener("message", ({ data }) => {
  if (data === "take-over") void self.skipWaiting();
});

// The text is from the user's own server, and only that can write one that this browser opens.
self.addEventListener("push", (event) => {
  let said = {};
  try {
    said = event.data.json();
  } catch {
    // A browser ends the permission of an app that shows nothing.
  }
  const text = (value, other) => (typeof value === "string" && value !== "" ? value : other);
  event.waitUntil(self.registration.showNotification(text(said.title, "ADE"), {
    body: text(said.body, "Something changed in a session"),
    tag: text(said.tag, "ade"),
    renotify: true,
    icon: "/icon-192.png",
    data: { session: text(said.session, ""), server: text(said.server, "") },
  }));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const { session, server } = event.notification.data ?? {};
  const open = session ? (server ? `${server}~${session}` : session) : "";
  event.waitUntil(self.clients.matchAll({ type: "window", includeUncontrolled: true }).then(async ([page]) => {
    if (!page) return void (await self.clients.openWindow(open ? `/#open=${encodeURIComponent(open)}` : "/"));
    await page.focus();
    page.postMessage({ open });
  }));
});
