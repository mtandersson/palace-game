// The build prepends ASSETS and VERSION. A page has loaded its game before a new
// version arrives, so a single window keeps playing and gets the new files on its
// next load. With more windows open, the new version waits until they close.
const prefix = "palace:" + self.registration.scope + ":";
const current = prefix + VERSION;
const assets = new Map(Object.entries(ASSETS).map(([name, hash]) =>
    [new URL(name, self.registration.scope).href, hash]));

self.addEventListener("install", event => {
    // All files must match the same release, even while Pages is updating.
    const requests = Array.from(assets, ([url, integrity]) =>
        new Request(url, { cache: "reload", integrity }));
    event.waitUntil(caches.open(current)
        .then(cache => cache.addAll(requests))
        .then(() => self.clients.matchAll({ type: "window", includeUncontrolled: true }))
        .then(windows => windows.length > 1 ? undefined : self.skipWaiting()));
});

self.addEventListener("activate", event => {
    event.waitUntil(caches.keys().then(keys => Promise.all(keys
        .filter(key => key.startsWith(prefix) && key !== current)
        .map(key => caches.delete(key)))));
});

self.addEventListener("fetch", event => {
    const request = event.request;
    if (request.method !== "GET") return;
    const url = new URL(request.url);
    if (request.mode === "navigate") url.search = "";
    const key = url.href === self.registration.scope ?
        new URL("index.html", self.registration.scope).href : url.href;
    // Large, optional table files have their own IndexedDB lifecycle.
    if (!assets.has(key)) return;
    event.respondWith((async () => {
        const cache = await caches.open(current);
        return await cache.match(key) || fetch(key, { integrity: assets.get(key) });
    })());
});
