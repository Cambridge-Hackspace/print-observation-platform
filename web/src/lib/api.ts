// Calling POP's API from a screen. Every write is sent as JSON, even with
// nothing to say, since the server refuses any other write (its CSRF
// defence), except a file sent to be printed (`sendFile`). An error carries
// the server's own words.

export type Answer<T> =
  | { ok: true; status: number; data: T }
  | { ok: false; status: number; error: string; /** The answer as sent, for a refusal that says more (#74). */ body?: unknown };

export async function call<T>(method: 'GET' | 'POST' | 'PUT' | 'DELETE', url: string, body?: unknown): Promise<Answer<T>> {
  let res: Response;
  try {
    res = await fetch(url, {
      method,
      headers: method === 'GET' ? {} : { 'Content-Type': 'application/json' },
      body: method === 'GET' ? undefined : JSON.stringify(body ?? {}),
    });
  } catch {
    return { ok: false, status: 0, error: 'POP didn’t answer. Check the connection and try again.' };
  }
  return answer<T>(res);
}

/** Send `file` to `url` as it is (#41): POP's one kind of write that is not
 *  JSON, which it takes only as `application/octet-stream`, named in
 *  `X-Filename`, percent-encoded since a header is ASCII. */
export async function sendFile<T>(url: string, file: File): Promise<Answer<T>> {
  let res: Response;
  try {
    res = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/octet-stream', 'X-Filename': encodeURIComponent(file.name) },
      body: file,
    });
  } catch {
    return { ok: false, status: 0, error: 'POP didn’t answer. Check the connection and try again.' };
  }
  return answer<T>(res);
}

async function answer<T>(res: Response): Promise<Answer<T>> {
  const text = await res.text();
  let parsed: unknown = null;
  try {
    parsed = text ? JSON.parse(text) : null;
  } catch {
    parsed = null;
  }
  if (res.ok) return { ok: true, status: res.status, data: parsed as T };
  const said = (parsed as { error?: unknown } | null)?.error;
  return { ok: false, status: res.status, error: typeof said === 'string' ? said : `POP answered ${res.status}.`, body: parsed };
}
