/**
 * Thin fetch helper for the bot dashboard API.
 * Dev: Astro proxies `/api` → local bot (astro.config.mjs).
 * Prod: same-origin (empty VITE_API_BASE).
 */

const API_BASE = (import.meta.env.VITE_API_BASE as string | undefined) ?? "";

export type ApiResult<T = unknown> = {
  ok: boolean;
  status: number;
  body: T & { error?: string };
};

export async function api<T = Record<string, unknown>>(
  path: string,
  init: RequestInit = {},
): Promise<ApiResult<T>> {
  const headers = new Headers(init.headers);
  if (init.body && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  try {
    const res = await fetch(`${API_BASE}${path}`, {
      credentials: "include",
      ...init,
      headers,
    });
    let body = {} as T & { error?: string };
    const text = await res.text();
    if (text) {
      try {
        body = JSON.parse(text) as T & { error?: string };
      } catch {
        body = { error: text.slice(0, 200) } as T & { error?: string };
      }
    }
    return { ok: res.ok, status: res.status, body };
  } catch {
    return {
      ok: false,
      status: 0,
      body: { error: "network error" } as T & { error?: string },
    };
  }
}

export function jsonPost(data: unknown): RequestInit {
  return { method: "POST", body: JSON.stringify(data) };
}

export function jsonMethod(method: string, data: unknown): RequestInit {
  return { method, body: JSON.stringify(data) };
}
