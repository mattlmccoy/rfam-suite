// Installable on HTTPS (e.g. through Tailscale). It never caches readings or commands: the rig
// state must always be live, so a lost connection shows as lost, never as an old screen.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", () => {});
