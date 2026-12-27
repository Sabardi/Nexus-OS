import { useCallback, useEffect, useRef, useState } from 'react';

export class ApiError extends Error {
  constructor(readonly status: number, readonly code: string, message: string) {
    super(message);
  }
}

/** Called when the session has ended, so that the app can show the sign-in page. */
let onSignedOut = () => {};
export function setSignedOutHandler(handler: () => void) {
  onSignedOut = handler;
}

export async function api<T>(method: string, path: string, body?: unknown): Promise<T> {
  let response: Response;
  try {
    response = await fetch(`/api${path}`, {
      method,
      headers: { 'X-Nexus-Request': '1', ...(method === 'GET' ? {} : { 'Content-Type': 'application/json' }) },
      body: method === 'GET' ? undefined : JSON.stringify(body ?? {}),
    });
  } catch {
    throw new ApiError(0, 'offline', 'NEXUS is not running');
  }
  const data = await response.json().catch(() => null);
  if (!response.ok) {
    if (response.status === 401 && path !== '/login' && path !== '/setup') onSignedOut();
    throw new ApiError(response.status, data?.error?.code ?? 'unknown', data?.error?.message ?? `Error ${response.status}`);
  }
  return data as T;
}

/** Load a resource and keep it fresh. Polling pauses while the tab is hidden. */
export function useData<T>(path: string | null, intervalMs = 0) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  const latest = useRef(0);
  const refresh = useCallback(async () => {
    if (path === null) return;
    // Only the newest request may update the state.
    const request = ++latest.current;
    try {
      const value = await api<T>('GET', path);
      if (request === latest.current) {
        setData(value);
        setError(null);
      }
    } catch (caught) {
      if (request === latest.current) setError(caught as ApiError);
    }
  }, [path]);
  useEffect(() => {
    void refresh();
    if (!intervalMs) return;
    const timer = setInterval(() => {
      if (!document.hidden) void refresh();
    }, intervalMs);
    return () => clearInterval(timer);
  }, [refresh, intervalMs]);
  return { data, error, refresh };
}
