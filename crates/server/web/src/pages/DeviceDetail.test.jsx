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

describe('资产与地址联动视图', () => {
  const current = { client_id: 'c1', hostname: '测试设备', last_seen: new Date().toISOString() };
  const details = { snapshots: [] };
  const renderTab = (tab, api) => render(<DeviceDetail api={api} current={current} details={details} tab={tab} onTabChange={() => {}} onBack={() => {}} onDeleted={() => {}} onRefresh={() => {}} />);

  it('展示主机资产、当前 IP 与联动异常', async () => {
    const now = new Date().toISOString();
    const api = vi.fn(() => Promise.resolve({
      device: { client_id: 'c1', name: '测试设备', online: true },
      host_assets: [{
        epandian_id: 'a1', asset_name: '主力笔记本', asset_code: 'PC-1', source: 'auto', state: 'suggested',
        confidence: 100, evidence: { asset_serial: 'SN12345678' }, sync_presence: 'present',
      }],
      component_count: 0, components: [], candidate_assets: [],
      current_ips: [{ address: '10.0.0.8', mac: 'AA:BB:CC:DD:EE:FF', state: 'active', source: 'agent', confidence: 100, last_seen: now, first_seen: now }],
      history_ips: [],
      anomalies: [{ id: 1, kind: 'serial_mismatch', severity: 'warning', detail: { linked_serial: 'SN1', device_serial: 'SN2', asset_serial: 'SN1' }, last_seen: now }],
    }));
    renderTab('linkage', api);
    expect(await screen.findByText('主力笔记本')).toBeInTheDocument();
    expect(api.mock.calls[0][0]).toBe('/api/admin/entities/device/c1');
    expect(await screen.findByText('10.0.0.8')).toBeInTheDocument();
    expect(screen.getByText('硬件序列号与资产序列号不一致')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '确认关联' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /忽\s*略/ })).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: /查看资产/ }).length).toBeGreaterThan(0);
  });

  it('联动接口失败时展示错误与重试入口', async () => {
    const api = vi.fn(() => Promise.reject(new Error('联动不可用')));
    renderTab('linkage', api);
    expect(await screen.findByText('无法读取资产与地址关联')).toBeInTheDocument();
    expect(screen.getByText('联动不可用')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /重\s*试/ })).toBeInTheDocument();
  });
});
