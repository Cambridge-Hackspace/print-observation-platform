// Alerts on this phone (#70): web push, opt-in per device. POP gives its
// key; the browser makes a subscription bound to it, which POP is given to
// push to. The browser asks the member first.

export type AlertsState = 'unsupported' | 'off' | 'on' | 'blocked';

/** What a phone needs: given, so tests can stand in for the browser. */
export type Browser = {
  serviceWorker: ServiceWorkerContainer;
  Notification: { permission: NotificationPermission; requestPermission(): Promise<NotificationPermission> };
  hasPush: boolean;
};

export function browser(): Browser | null {
  if (typeof navigator === 'undefined' || !('serviceWorker' in navigator)) return null;
  if (typeof window === 'undefined' || !('PushManager' in window) || !('Notification' in window)) return null;
  return { serviceWorker: navigator.serviceWorker, Notification: window.Notification, hasPush: true };
}

/** POP's key, base64url, as the bytes a subscription is bound to. */
export function keyBytes(key: string): Uint8Array {
  const b64 = key.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (key.length % 4)) % 4);
  return Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
}

/** Whether this phone takes POP's alerts now. */
export async function state(b: Browser | null): Promise<AlertsState> {
  if (!b) return 'unsupported';
  if (b.Notification.permission === 'denied') return 'blocked';
  const reg = await b.serviceWorker.getRegistration('/');
  const sub = await reg?.pushManager.getSubscription();
  return sub ? 'on' : 'off';
}

/** Ask, then subscribe: the subscription to give POP, or why not. */
export async function subscribe(b: Browser, key: string): Promise<PushSubscriptionJSON | 'blocked'> {
  const allowed = await b.Notification.requestPermission();
  if (allowed !== 'granted') return 'blocked';
  const reg = await b.serviceWorker.register('/sw.js', { scope: '/' });
  await b.serviceWorker.ready;
  const sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: keyBytes(key) as BufferSource });
  return sub.toJSON();
}

/** Stop: the endpoint POP should forget, if there was one. */
export async function unsubscribe(b: Browser): Promise<string | null> {
  const reg = await b.serviceWorker.getRegistration('/');
  const sub = await reg?.pushManager.getSubscription();
  if (!sub) return null;
  await sub.unsubscribe();
  return sub.endpoint;
}
