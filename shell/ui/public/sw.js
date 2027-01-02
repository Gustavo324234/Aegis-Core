// Minimal Aegis OS PWA Service Worker — caches static shell icons only.
// Never intercepts API, OpenAI /v1 gateway, or WebSocket requests.

const CACHE_NAME = 'aegis-shell-static-v1';
const STATIC_ASSETS = [
  '/favicon.png',
  '/apple-touch-icon.png',
  '/pwa-192.png',
  '/pwa-512.png',
  '/manifest.webmanifest',
];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE_NAME).then((cache) => cache.addAll(STATIC_ASSETS)).catch(() => undefined),
  );
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys().then((keys) =>
      Promise.all(
        keys.filter((key) => key !== CACHE_NAME).map((key) => caches.delete(key)),
      ),
    ),
  );
  self.clients.claim();
});

self.addEventListener('fetch', (event) => {
  const req = event.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  if (
    url.origin !== self.location.origin ||
    url.pathname.startsWith('/api/') ||
    url.pathname.startsWith('/v1/') ||
    url.pathname.startsWith('/ws/')
  ) {
    return;
  }
  if (!STATIC_ASSETS.includes(url.pathname)) {
    return;
  }
  event.respondWith(
    caches.match(req).then((cached) => cached || fetch(req)),
  );
});
