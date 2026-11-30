// Alerts on this phone (#70), against a stand-in for the browser's push.
import { describe, expect, it, vi } from 'vitest';
import { keyBytes, state, subscribe, unsubscribe, type Browser } from './alerts';

/** A browser whose permission starts as `permission`, and grants `answer`. */
function fake(permission: NotificationPermission, answer: NotificationPermission = 'granted') {
  let sub: { endpoint: string; toJSON(): PushSubscriptionJSON; unsubscribe: () => Promise<boolean> } | null = null;
  const subscribed: unknown[] = [];
  const pushManager = {
    getSubscription: vi.fn(async () => sub),
    subscribe: vi.fn(async (opts: PushSubscriptionOptionsInit) => {
      subscribed.push(opts);
      sub = {
        endpoint: 'https://fcm.googleapis.com/fcm/send/abc',
        toJSON: () => ({ endpoint: 'https://fcm.googleapis.com/fcm/send/abc', keys: { p256dh: 'pk', auth: 'au' } }),
        unsubscribe: vi.fn(async () => {
          sub = null;
          return true;
        }),
      };
      return sub;
    }),
  };
  let registered = false;
  const reg = { pushManager };
  const serviceWorker = {
    register: vi.fn(async () => {
      registered = true;
      return reg;
    }),
    getRegistration: vi.fn(async () => (registered ? reg : undefined)),
    ready: Promise.resolve(reg),
  };
  const b = {
    serviceWorker: serviceWorker as unknown as ServiceWorkerContainer,
    Notification: { permission, requestPermission: vi.fn(async () => answer) },
    hasPush: true,
  } satisfies Browser;
  return { b, serviceWorker, subscribed };
}

describe('alerts on this phone', () => {
  it('reads POP’s key as the bytes a subscription binds to', () => {
    const bytes = Uint8Array.from({ length: 65 }, (_, i) => (i * 37) % 256);
    const key = Buffer.from(bytes).toString('base64url');
    expect(keyBytes(key)).toEqual(bytes);
  });

  it('asks first, and subscribes bound to POP’s key only once allowed', async () => {
    const key = Buffer.from(Uint8Array.from({ length: 65 }, (_, i) => i)).toString('base64url');
    const no = fake('default', 'denied');
    expect(await subscribe(no.b, key)).toBe('blocked');
    expect(no.serviceWorker.register).not.toHaveBeenCalled();

    const yes = fake('default');
    expect(await state(yes.b)).toBe('off');
    expect(await subscribe(yes.b, key)).toEqual({
      endpoint: 'https://fcm.googleapis.com/fcm/send/abc',
      keys: { p256dh: 'pk', auth: 'au' },
    });
    expect(yes.serviceWorker.register).toHaveBeenCalledWith('/sw.js', { scope: '/' });
    expect(yes.subscribed).toEqual([{ userVisibleOnly: true, applicationServerKey: keyBytes(key) }]);
    expect(await state(yes.b)).toBe('on');
    // Stopped: the endpoint POP should forget.
    expect(await unsubscribe(yes.b)).toBe('https://fcm.googleapis.com/fcm/send/abc');
    expect(await state(yes.b)).toBe('off');
    expect(await unsubscribe(yes.b)).toBeNull();
  });

  it('says when the phone blocks alerts, and when the browser has none', async () => {
    expect(await state(fake('denied').b)).toBe('blocked');
    expect(await state(null)).toBe('unsupported');
  });
});
