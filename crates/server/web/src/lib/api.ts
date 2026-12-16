import { SESSION_KEY } from './constants';

export { SESSION_KEY };

export class ApiError extends Error {
  status: number;
  constructor(message: string, status: number) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
  }
}

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : '请求失败';
}

export function isAbortError(error: unknown): boolean {
  return error instanceof DOMException && error.name === 'AbortError';
}

export function credentialsRead(): string {
  try { return sessionStorage.getItem(SESSION_KEY) || ''; } catch { return ''; }
}

export function encodeCredentials(user: string, password: string): string {
  return btoa(Array.from(new TextEncoder().encode(`${user}:${password}`), (byte) => String.fromCharCode(byte)).join(''));
}

export interface ApiOptions extends Omit<RequestInit, 'headers'> {
  headers?: Record<string, string>;
  /** 传入 JSON 对象时自动序列化并设置 Content-Type */
  json?: unknown;
}

export type ApiClient = (path: string, options?: ApiOptions) => Promise<any>;

export function createApiClient(credentials: string, onUnauthorized: () => void): ApiClient {
  return async (path, options = {}) => {
    const { json, headers, ...rest } = options;
    const init: RequestInit = {
      ...rest,
      cache: 'no-store',
      headers: {
        Authorization: `Basic ${credentials}`,
        ...(json !== undefined ? { 'Content-Type': 'application/json' } : {}),
        ...(headers || {}),
      },
    };
    if (json !== undefined) init.body = JSON.stringify(json);
    const response = await fetch(path, init);
    if (response.status === 401) {
      onUnauthorized();
      throw new ApiError('登录已失效，请重新登录', 401);
    }
    const data = await response.json().catch(() => ({}));
    if (!response.ok) throw new ApiError(data.error || `请求失败（HTTP ${response.status}）`, response.status);
    return data;
  };
}
