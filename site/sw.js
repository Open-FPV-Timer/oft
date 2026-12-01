// Until 2026-12 this address served the Node's page, which installed a service worker here
// that answers from its own cache. This one replaces it and removes itself, so a browser
// that visited before sees the new site. The Node's page now lives under node/ with its own.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil((async () => {
  for (const k of await caches.keys()) await caches.delete(k);
  await self.registration.unregister();
  for (const c of await self.clients.matchAll({ type: "window" })) c.navigate(c.url);
})()));
