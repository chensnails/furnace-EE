import React from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import DeviceDetail from './DeviceDetail';

afterEach(cleanup);

describe('详情请求失败', () => {
  const current = { client_id: 'c1', hostname: '测试设备', last_seen: new Date().toISOString() };
  const details = { snapshots: [{ id: 1 }] };
  const renderTab = (tab, api) => render(<DeviceDetail api={api} current={current} details={details} tab={tab} onTabChange={() => {}} onBack={() => {}} onDeleted={() => {}} onRefresh={() => {}} />);
  it('变更请求失败时仍显示硬件快照', async () => {
    const api = vi.fn((path) => path.endsWith('/changes') ? Promise.reject(new Error('变更不可用')) : Promise.resolve({ payload: { hardware: { computer: { model: '测试型号' } } } }));
    renderTab('hardware', api);
    expect(await screen.findByText('测试型号')).toBeInTheDocument();
  });
  it('快照读取失败时明确展示错误', async () => {
    const api = vi.fn((path) => path.startsWith('/api/snapshots/') ? Promise.reject(new Error('快照不可用')) : Promise.resolve({ changes: [] }));
    renderTab('hardware', api);
    expect(await screen.findByText('快照读取失败')).toBeInTheDocument();
    expect(screen.getByText('快照不可用')).toBeInTheDocument();
  });
  it('变更读取失败时不误显示空记录', async () => {
    const api = vi.fn((path) => path.endsWith('/changes') ? Promise.reject(new Error('变更不可用')) : Promise.resolve({ payload: {} }));
    renderTab('parts', api);
    expect(await screen.findByText('部件变更读取失败')).toBeInTheDocument();
    expect(screen.queryByText('暂无部件变更记录')).not.toBeInTheDocument();
  });
});
