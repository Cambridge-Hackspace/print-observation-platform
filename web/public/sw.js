// POP's service worker (#70): the alerts a member allowed on this phone.
// POP encrypts each for this phone and signs it as POP (crates/pop-server/
// src/push.rs); the browser opens it and hands it here.
//
// It caches nothing and serves nothing: the app is POP's to serve.

self.addEventListener('push', (event) => {
  let alert = {};
  try {
    alert = event.data ? event.data.json() : {};
  } catch {
    // Not POP's: shown plainly.
  }
  const title = typeof alert.title === 'string' && alert.title ? alert.title : 'POP';
  event.waitUntil(
    self.registration.showNotification(title, {
      body: typeof alert.body === 'string' ? alert.body : undefined,
      // A second alert of the same event replaces the first.
      tag: typeof alert.tag === 'string' ? alert.tag : undefined,
      icon: '/icon-192.png',
      data: { url: typeof alert.url === 'string' ? alert.url : '/' },
    }),
  );
});

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  // Only ever POP's own pages.
  let url = new URL('/', self.location.origin).href;
  try {
    const u = new URL(event.notification.data?.url ?? '/', self.location.origin);
    if (u.origin === self.location.origin) url = u.href;
  } catch {
    // '/' it is.
  }
  event.waitUntil(
    (async () => {
      const open = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
      const mine = open.find((c) => new URL(c.url).origin === self.location.origin);
      if (mine) {
        await mine.focus();
        if ('navigate' in mine) await mine.navigate(url);
        return;
      }
      await self.clients.openWindow(url);
    })(),
  );
});
