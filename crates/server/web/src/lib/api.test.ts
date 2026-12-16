import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient, encodeCredentials, isAbortError } from './api';

describe('API 客户端', () => {
  afterEach(() => { vi.unstubAllGlobals(); });

  it('自动附带 Basic 鉴权并序列化 JSON', async () => {
    const fetchMock = vi.fn(async () => new Response(JSON.stringify({ ok: true }), { status: 200 }));
    vi.stubGlobal('fetch', fetchMock);
    const api = createApiClient('token', () => {});
    const result = await api('/api/test', { method: 'POST', json: { a: 1 } });
    expect(result).toEqual({ ok: true });
    const [url, init] = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(url).toBe('/api/test');
    expect(init.cache).toBe('no-store');
    expect(init.headers).toMatchObject({ Authorization: 'Basic token', 'Content-Type': 'application/json' });
    expect(init.body).toBe('{"a":1}');
  });

  it('401 时回调 onUnauthorized 并抛出可读错误', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({}), { status: 401 })));
    const onUnauthorized = vi.fn();
    const api = createApiClient('token', onUnauthorized);
    await expect(api('/api/clients')).rejects.toThrow('登录已失效，请重新登录');
    expect(onUnauthorized).toHaveBeenCalledOnce();
  });

  it('优先使用服务端返回的 error 字段', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ error: '参数无效' }), { status: 400 })));
    const api = createApiClient('token', () => {});
    await expect(api('/api/test')).rejects.toThrow('参数无效');
  });

  it('识别 AbortError', () => {
    expect(isAbortError(new DOMException('aborted', 'AbortError'))).toBe(true);
    expect(isAbortError(new Error('other'))).toBe(false);
  });

  it('凭据编码支持非 ASCII 用户名', () => {
    expect(encodeCredentials('管理员', 'pass')).toBe(btoa(String.fromCharCode(...new TextEncoder().encode('管理员:pass'))));
  });
});
