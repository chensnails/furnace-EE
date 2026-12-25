import React from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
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
  const renderTab = (tab, api, onRefresh = () => {}) => render(<DeviceDetail api={api} current={current} details={details} tab={tab} onTabChange={() => {}} onBack={() => {}} onDeleted={() => {}} onRefresh={onRefresh} />);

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

  it('支持从设备手动检索资产台账并建立人工主机关联', async () => {
    const api = vi.fn((path) => {
      if (path.startsWith('/api/admin/it-assets/assets')) {
        return Promise.resolve({
          total: 1,
          items: [{
            epandian_id: 'a9', asset_name: '备用笔记本', asset_code: 'IT-009',
            serial_no: 'SN-9001', user_name: '王五', linkage: null,
          }],
        });
      }
      if (path === '/api/admin/linkage/device-asset') return Promise.resolve({ ok: true });
      return Promise.resolve({
        device: { client_id: 'c1', name: '测试设备' }, host_assets: [], component_count: 0,
        components: [], candidate_assets: [], current_ips: [], history_ips: [], anomalies: [],
      });
    });
    const onRefresh = vi.fn();
    renderTab('linkage', api, onRefresh);
    fireEvent.click(await screen.findByRole('button', { name: /手\s*动\s*关\s*联\s*资\s*产/ }));
    expect(await screen.findByText('备用笔记本')).toBeInTheDocument();
    expect(api.mock.calls.some(([path]) => path.startsWith('/api/admin/it-assets/assets?q='))).toBe(true);
    fireEvent.click(screen.getByText('备用笔记本'));
    fireEvent.click(screen.getByRole('button', { name: '关联资产' }));
    await waitFor(() => {
      expect(api).toHaveBeenCalledWith('/api/admin/linkage/device-asset', {
        method: 'POST',
        json: { client_id: 'c1', epandian_id: 'a9', scope: 'host' },
      });
      expect(onRefresh).toHaveBeenCalled();
    });
    expect(await screen.findByText(/已手动关联「备用笔记本」为主机资产/)).toBeInTheDocument();
  });

  it('已人工关联其他设备的资产在手动选择时给出占用提示', async () => {
    const api = vi.fn((path) => {
      if (path.startsWith('/api/admin/it-assets/assets')) {
        return Promise.resolve({
          total: 1,
          items: [{
            epandian_id: 'a8', asset_name: '在役台式机', asset_code: 'IT-008',
            serial_no: 'SN-8001', user_name: '李四',
            linkage: { client_id: 'other', device_name: '旧设备', state: 'confirmed', source: 'manual' },
          }],
        });
      }
      return Promise.resolve({
        device: { client_id: 'c1', name: '测试设备' }, host_assets: [], component_count: 0,
        components: [], candidate_assets: [], current_ips: [], history_ips: [], anomalies: [],
      });
    });
    renderTab('linkage', api);
    fireEvent.click(await screen.findByRole('button', { name: /手\s*动\s*关\s*联\s*资\s*产/ }));
    fireEvent.click(await screen.findByText('在役台式机'));
    expect(await screen.findByText(/该资产已人工关联设备「旧设备」/)).toBeInTheDocument();
  });

  it('关联操作期间禁用并发按钮并保留失败状态反馈', async () => {
    let finish;
    const api = vi.fn((path) => {
      if (path.startsWith('/api/admin/it-assets/assets')) {
        return Promise.resolve({
          items: [{ epandian_id: 'a9', asset_name: '备用笔记本', asset_code: 'IT-009', serial_no: 'SN-9', user_name: '王五', linkage: null }],
        });
      }
      if (path === '/api/admin/linkage/device-asset') {
        return new Promise((_, reject) => { finish = () => reject(new Error('资产已人工关联设备「旧设备」')); });
      }
      return Promise.resolve({
        device: { client_id: 'c1', name: '测试设备' }, host_assets: [], component_count: 0,
        components: [], candidate_assets: [], current_ips: [], history_ips: [], anomalies: [],
      });
    });
    renderTab('linkage', api);
    fireEvent.click(await screen.findByRole('button', { name: /手\s*动\s*关\s*联\s*资\s*产/ }));
    fireEvent.click(await screen.findByText('备用笔记本'));
    fireEvent.click(screen.getByRole('button', { name: '关联资产' }));
    await waitFor(() => expect(screen.getByRole('button', { name: /重新对账/ })).toBeDisabled());
    finish();
    expect((await screen.findAllByText(/资产已人工关联设备「旧设备」/)).length).toBeGreaterThan(0);
    await waitFor(() => expect(screen.getByRole('button', { name: /重新对账/ })).not.toBeDisabled());
  });

  it('候选资产已被其他设备人工确认占用时禁用确认并提示', async () => {
    const api = vi.fn(() => Promise.resolve({
      device: { client_id: 'c1', name: '测试设备' }, host_assets: [], component_count: 0,
      components: [],
      candidate_assets: [{
        epandian_id: 'a2', asset_name: '在役设备', asset_code: 'IT-002', serial_no: 'SN-88888888',
        score: 95, reason: '序列号一致，待确认',
        linkage: { client_id: 'other', device_name: '旧设备', state: 'confirmed', source: 'manual' },
      }],
      current_ips: [], history_ips: [], anomalies: [],
    }));
    renderTab('linkage', api);
    expect(await screen.findByText('已人工关联设备「旧设备」，需先解除原关联')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '确认为主机资产' })).toBeDisabled();
  });

  it('解除自动建议关联提示下次对账可能重新建议', async () => {
    const api = vi.fn((path, options) => {
      if (path === '/api/admin/linkage/device-asset' && options?.method === 'DELETE') {
        return Promise.resolve({ ok: true, released: 1, auto_reattach: true });
      }
      return Promise.resolve({
        device: { client_id: 'c1', name: '测试设备' },
        host_assets: [{ epandian_id: 'a1', asset_name: '主力笔记本', asset_code: 'PC-1', source: 'auto', state: 'suggested', sync_presence: 'present' }],
        component_count: 0, components: [], candidate_assets: [],
        current_ips: [], history_ips: [], anomalies: [],
      });
    });
    renderTab('linkage', api);
    fireEvent.click(await screen.findByRole('button', { name: '解除建议' }));
    expect(await screen.findByText(/下次对账若序列号仍匹配会重新生成建议/)).toBeInTheDocument();
  });

  it('当前 IP 支持接入端口跳转、解除绑定与手工绑定', async () => {
    const now = new Date().toISOString();
    const api = vi.fn((path, options) => {
      if (path === '/api/admin/linkage/device-address' && options?.method === 'DELETE') {
        return Promise.resolve({ ok: true });
      }
      if (path === '/api/admin/linkage/device-address' && options?.method === 'POST') {
        return Promise.resolve({ ok: true, virtual: true });
      }
      return Promise.resolve({
        device: { client_id: 'c1', name: '测试设备' }, host_assets: [], component_count: 0,
        components: [], candidate_assets: [],
        current_ips: [{ address: '10.100.137.46', mac: '08:00:27:11:22:33', state: 'active', source: 'agent', virtual: true, last_seen: now, first_seen: now }],
        history_ips: [], anomalies: [],
      });
    });
    renderTab('linkage', api);
    expect(await screen.findByText('10.100.137.46')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: '查看接入端口' })).toHaveAttribute('href', '#/nms?tab=access&q=10.100.137.46');
    fireEvent.click(screen.getByRole('button', { name: '解除绑定' }));
    expect(await screen.findByText(/已解除地址 10.100.137.46 的绑定/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /绑\s*定\s*地\s*址/ }));
    fireEvent.change(screen.getByPlaceholderText('IP 地址，如 10.100.137.46'), { target: { value: '10.100.137.47' } });
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: '绑定地址' }));
    await waitFor(() => expect(api).toHaveBeenCalledWith('/api/admin/linkage/device-address', {
      method: 'POST',
      json: { client_id: 'c1', address: '10.100.137.47', mac: undefined },
    }));
  });
});
