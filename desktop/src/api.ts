/**
 * Unified transport for the Organon core API.
 *
 * - In the Tauri desktop shell the call goes through the `api_request` IPC
 *   command and receives `{status, data}` or `{status, error, message}`.
 * - In a plain browser (`organon ui`) the call is a same-origin `fetch` against
 *   the embedded HTTP server, authenticated with `X-Organon-Token`.
 *
 * Both paths throw `ApiError` with the same `status`, `code` and `message`.
 */
import { invoke } from '@tauri-apps/api/core';

export class ApiError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

interface TauriEnvelope<T> {
  status: number;
  data?: T;
  error?: string;
  message?: string;
}

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

const TOKEN_KEY = 'organon_token';

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/**
 * Read the one-time session token from the launch URL once, persist it in
 * `sessionStorage` as a fallback, and strip it from the address bar.
 */
function initBrowserToken(): string {
  if (typeof window === 'undefined') return '';
  try {
    const params = new URLSearchParams(window.location.search);
    const fromUrl = params.get('token');
    if (fromUrl) {
      try {
        window.sessionStorage.setItem(TOKEN_KEY, fromUrl);
      } catch {
        /* sessionStorage can be unavailable under strict privacy modes */
      }
      try {
        window.history.replaceState({}, document.title, window.location.pathname);
      } catch {
        /* ignore history failures */
      }
      return fromUrl;
    }
    try {
      return window.sessionStorage.getItem(TOKEN_KEY) ?? '';
    } catch {
      return '';
    }
  } catch {
    return '';
  }
}

const sessionToken = initBrowserToken();

export function hasSessionToken(): boolean {
  return isTauriRuntime() || sessionToken.length > 0;
}

function parseJsonSafe(text: string): unknown {
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

export async function apiCall<T>(method: 'GET' | 'POST', route: string, body?: unknown): Promise<T> {
  if (isTauriRuntime()) {
    let res: TauriEnvelope<T> | null | undefined;
    try {
      res = await invoke<TauriEnvelope<T>>('api_request', {
        method,
        path: route,
        body: body ?? {},
      });
    } catch (err) {
      throw new ApiError(
        0,
        'ipc_error',
        err instanceof Error ? err.message : typeof err === 'string' ? err : 'Desktop bridge unavailable',
      );
    }
    if (res && res.status === 200) {
      return res.data as T;
    }
    throw new ApiError(res?.status ?? 400, res?.error ?? 'api_error', res?.message ?? 'Request failed');
  }

  const headers: Record<string, string> = { 'Content-Type': 'application/json' };
  if (sessionToken) headers['X-Organon-Token'] = sessionToken;

  let response: Response;
  try {
    response = await fetch(route, {
      method,
      headers,
      body: method === 'GET' ? undefined : JSON.stringify(body ?? {}),
    });
  } catch (err) {
    throw new ApiError(0, 'network_error', err instanceof Error ? err.message : 'Network request failed');
  }

  const text = await response.text();
  const data = parseJsonSafe(text) as Record<string, unknown> | null;
  if (response.ok) {
    return data as T;
  }
  const code = typeof data?.error === 'string' ? data.error : 'http_error';
  const message =
    typeof data?.message === 'string' && data.message
      ? data.message
      : response.statusText || `Request failed with status ${response.status}`;
  throw new ApiError(response.status, code, message);
}

export function isApiError(err: unknown): err is ApiError {
  return err instanceof ApiError || (typeof err === 'object' && err !== null && 'code' in err && 'status' in err);
}

export function errorMessage(err: unknown): string {
  if (err instanceof Error) return err.message;
  if (typeof err === 'string') return err;
  return 'Unexpected error';
}

export function errorCode(err: unknown): string {
  if (isApiError(err)) return err.code;
  return 'error';
}

export function errorStatus(err: unknown): number {
  if (isApiError(err)) return Number(err.status) || 0;
  return 0;
}
