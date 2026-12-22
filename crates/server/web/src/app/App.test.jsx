import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { HashRouter } from 'react-router-dom';
import App from './App';
import { SESSION_KEY } from '../lib/constants';

const now = new Date().toISOString();
const CLIENTS = [
  {
    client_id: 'c1', hostname: 'PC-001', note: '财务电脑', os_name: 'Windows 11', app_version: '1.0.0',
    client_kind: 'probe', last_seen: now, manufacturer: 'Dell', model: 'OptiPlex', snapshot_count: 1,
    cpu_percent: 12.5, memory_percent: 40.2, part_change_versions: 0, ip_addresses: ['10.0.0.8'], mac_addresses: ['AA:BB:CC:DD:EE:FF'],
  },
];

function jsonResponse(data) {
  return new Response(JSON.stringify(data), { status: 200, headers: { 'Content-Type': 'application/json' } });
}

function installFetchMock() {
  const fetchMock = vi.fn(async (input) => {
    const url = String(input);
    if (url === '/api/clients') return jsonResponse({ clients: CLIENTS });
    if (url === '/api/alerts') return jsonResponse({ alerts: [] });
    if (url === '/api/events') return jsonResponse({ events: [] });
    if (url === '/api/admin/groups') return jsonResponse({ groups: [] });
    if (url === '/api/admin/tags') return jsonResponse({ tags: [] });
    if (url.startsWith('/api/search')) return jsonResponse({ latest_ids: [], historical_ids: [] });
    if (url === '/api/clients/c1') return jsonResponse({ client: CLIENTS[0], snapshots: [] });
    if (url.startsWith('/api/clients/c1/telemetry')) return jsonResponse({ samples: [] });
    if (url.startsWith('/api/snapshots/')) return jsonResponse({ payload: { hardware: {} } });
    if (url.endsWith('/changes')) return jsonResponse({ changes: [] });
    return jsonResponse({});
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

describe('App 冒烟测试', () => {
  beforeEach(() => {
    sessionStorage.clear();
    localStorage.clear();
    window.history.replaceState(null, '', '#/devices');
    installFetchMock();
  });
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it('未登录时展示登录页，登录后进入设备中心并显示真实连接状态', async () => {
    render(<HashRouter><App /></HashRouter>);
    expect(screen.getByRole('heading', { level: 1, name: '登录控制台' })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('用户名'), { target: { value: 'admin' } });
    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'password-123' } });
    fireEvent.click(screen.getByRole('button', { name: '进入控制台' }));
    expect(await screen.findByRole('heading', { level: 1, name: '设备中心' }, { timeout: 5000 })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByText('服务已连接')).toBeInTheDocument());
    expect(await screen.findByText('财务电脑')).toBeInTheDocument();
    expect(document.documentElement.getAttribute('theme-mode')).toBe('dark');
  });

  it('未知 hash 会提示并重定向到设备页', async () => {
    sessionStorage.setItem(SESSION_KEY, btoa('admin:password-123'));
    window.history.replaceState(null, '', '#/not-exist');
    render(<HashRouter><App /></HashRouter>);
    await waitFor(() => expect(window.location.hash).toBe('#/devices'));
    expect(await screen.findByRole('heading', { level: 1, name: '设备中心' }, { timeout: 5000 })).toBeInTheDocument();
  });

  it('统计卡片支持快捷筛选并保留清除入口', async () => {
    sessionStorage.setItem(SESSION_KEY, btoa('admin:password-123'));
    render(<HashRouter><App /></HashRouter>);
    const online = await screen.findByRole('button', { name: /当前在线/ });
    fireEvent.click(online);
    expect(await screen.findByText('状态：在线')).toBeInTheDocument();
    expect(online).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: '清空筛选' }));
    await waitFor(() => expect(online).toHaveAttribute('aria-pressed', 'false'));
  });

  it('深链打开设备详情与指定标签', async () => {
    sessionStorage.setItem(SESSION_KEY, btoa('admin:password-123'));
    window.history.replaceState(null, '', '#/devices/c1?tab=hardware');
    const fetchMock = installFetchMock();
    render(<HashRouter><App /></HashRouter>);
    expect(await screen.findByRole('heading', { level: 1, name: '财务电脑' })).toBeInTheDocument();
    await waitFor(() => expect(fetchMock.mock.calls.some(([url]) => String(url) === '/api/clients/c1')).toBe(true));
    expect(await screen.findByText('硬件配置')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /返回设备列表/ })).toBeInTheDocument();
    expect(screen.queryByText('终端列表')).not.toBeInTheDocument();
  });

  it('接口失败时顶栏显示连接异常并可重试', async () => {
    sessionStorage.setItem(SESSION_KEY, btoa('admin:password-123'));
    const fetchMock = vi.fn(async () => jsonResponse({}));
    fetchMock.mockImplementation(async () => new Response(JSON.stringify({ error: '服务不可用' }), { status: 503 }));
    vi.stubGlobal('fetch', fetchMock);
    render(<HashRouter><App /></HashRouter>);
    expect(await screen.findByText('连接异常')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /重\s*试/ })).toBeInTheDocument();
  });
});
