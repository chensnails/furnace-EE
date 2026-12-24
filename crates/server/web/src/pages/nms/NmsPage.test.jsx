import React from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import NmsPage from '../NmsPage';

const settings = {
  base_url: 'http://10.100.20.51:8000',
  sync_interval_sec: 300,
  token_configured: true,
  token_masked: '••••••',
  last_sync_at: '2026-12-24T01:00:00Z',
  last_sync_status: 'ok',
  last_sync_error: '',
  server_version: '26.12.0',
  server_devices: 64,
  server_ports: 3420,
  server_sensors: 1478,
  encryption: 'ring AES-256-GCM (nms.key)',
  api_mode: 'librenms-readonly',
};

const overview = {
  settings,
  devices: { total: 64, up: 62, down: 2, linked_assets: 18 },
  interfaces: { physical_total: 3420, physical_up: 3400, physical_down: 20 },
  links: { active: 95 },
  alerts: { active: 2, acknowledged: 1 },
  access: {
    fdb_entries: 31885,
    mac_addresses: 3212,
    active_ports: 979,
    known_macs: 32,
    total_client_macs: 57,
    owner_matched_macs: 21,
    coverage_percent: 56.1,
    fdb_synced_at: '2026-12-24T01:00:00Z',
  },
  recent_devices: [{
    id: 1,
    hostname: '10.100.10.1',
    mgmt_ip: '10.100.10.1',
    name: '核心交换机',
    system_name: 'gl-idc-core-10.1',
    vendor: 'Huawei',
    model: 'S5720',
    device_type: 'switch',
    status: 'up',
    ports_down: 1,
    ports_total: 48,
    active_alerts: 1,
    asset_code: 'AST-0001',
    asset_match: 'serial',
    last_polled_at: '2026-12-24T01:00:00Z',
  }],
  recent_alerts: [{
    id: 9,
    device_id: 1,
    device_name: '核心交换机',
    device_ip: '10.100.10.1',
    rule_name: 'Port Down',
    severity: 'critical',
    message: 'GigabitEthernet0/0/1 is down',
    timestamp: '2026-12-24T00:50:00Z',
    active: true,
    ack_note: '',
    ack_at: '',
  }],
  down_ports: [{
    id: 5,
    device_id: 1,
    device_name: '核心交换机',
    device_ip: '10.100.10.1',
    name: 'GigabitEthernet0/0/1',
    oper_status: 'down',
    speed_bps: 1_000_000_000,
    last_polled_at: '2026-12-24T01:00:00Z',
  }],
  synced_at: '2026-12-24T01:00:00Z',
};

const accessData = {
  query: '',
  summary: overview.access,
  total: 1,
  primary_total: 1,
  items: [{
    fdb_id: 501,
    primary: true,
    mac: '9c65ebf17c00',
    mac_formatted: '9c:65:eb:f1:7c:00',
    client_id: 'CL-1',
    hostname: 'DESKTOP-FURNACE',
    ip_addresses: ['10.100.32.51'],
    owner: '张芸',
    owner_department: '信息部',
    owner_email: 'zhangyun@example.com',
    owner_code: '',
    client_asset_code: 'AST-CONF',
    owner_match: '人工确认',
    owner_confidence: 98,
    owner_evidence: ['资产使用人（人工确认）'],
    confidence: 95,
    confidence_label: '高',
    evidence: ['终端网卡绑定', 'LibreNMS FDB'],
    last_seen: '2026-12-24T01:00:00Z',
    port: {
      id: 100,
      device_id: 1,
      device_name: '核心交换机',
      device_ip: '10.100.10.1',
      device_asset_code: 'AST-0001',
      device_asset_name: '',
      name: 'GigabitEthernet1/0/5',
      description: '',
      oper_status: 'up',
      speed_bps: 1_000_000_000,
      vlan: 10,
      is_physical: true,
      mac_count: 13,
      fdb_updated_at: '2026-12-24T01:00:00Z',
    },
  }],
};

describe('NmsPage（LibreNMS 集成模式）', () => {
  it('总览展示 LibreNMS 同步统计、Down 端口与活动告警', async () => {
    const api = vi.fn(() => Promise.resolve(overview));
    render(<NmsPage api={api} params={{ tab: 'overview' }} />);
    expect(await screen.findByText('LibreNMS 26.12.0 · 同步状态：同步正常')).toBeInTheDocument();
    expect(screen.getAllByText('64').length).toBeGreaterThan(0);
    expect(screen.getAllByText('核心交换机').length).toBeGreaterThan(0);
    expect(screen.getByText('GigabitEthernet0/0/1')).toBeInTheDocument();
    expect(screen.getByText('GigabitEthernet0/0/1 is down')).toBeInTheDocument();
    expect(screen.getByText('终端接入定位')).toBeInTheDocument();
    expect(screen.getByText('56.1%')).toBeInTheDocument();
  });

  it('接入定位可按 IP 查询终端接入交换机端口', async () => {
    const api = vi.fn((path) => {
      if (path === '/api/admin/nms/overview') return Promise.resolve(overview);
      if (path.startsWith('/api/admin/nms/access')) return Promise.resolve(accessData);
      return Promise.resolve({});
    });
    render(<NmsPage api={api} params={{ tab: 'access' }} />);
    expect(await screen.findByText('DESKTOP-FURNACE')).toBeInTheDocument();
    expect(screen.getByText('9c:65:eb:f1:7c:00')).toBeInTheDocument();
    expect(screen.getByText('GigabitEthernet1/0/5')).toBeInTheDocument();
    expect(screen.getByText('终端网卡绑定')).toBeInTheDocument();
    expect(screen.getByText('张芸')).toBeInTheDocument();
    expect(screen.getByText('人工确认')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('查询终端接入端口'), { target: { value: '10.100.32.51' } });
    fireEvent.click(screen.getByRole('button', { name: /定位/ }));
    await waitFor(() => expect(api.mock.calls.some(([path]) => path === '/api/admin/nms/access?q=10.100.32.51')).toBe(true));
  });

  it('接入设置可测试连接并执行同步', async () => {
    const api = vi.fn((path, options) => {
      if (path === '/api/admin/nms/overview') return Promise.resolve(overview);
      if (path === '/api/admin/nms/settings/test') return Promise.resolve({ ok: true, version: '26.12.0', devices: 64, ports: 3420, sensors: 1478 });
      if (path === '/api/admin/nms/sync') return Promise.resolve({ ok: true, devices: 64, ports: 3420, links: 95, alerts: 0, linked_assets: 18, server_version: '26.12.0' });
      return Promise.resolve({});
    });
    render(<NmsPage api={api} params={{ tab: 'settings' }} />);
    expect(await screen.findByDisplayValue('http://10.100.20.51:8000')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '测试连接' }));
    expect(await screen.findByText('连接正常 · LibreNMS 26.12.0')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /立即同步/ }));
    await waitFor(() => expect(api).toHaveBeenCalledWith('/api/admin/nms/sync', { method: 'POST' }));
  });

  it('告警与对账合并网络与终端告警并展示 Down 端口降噪清单', async () => {
    const unified = {
      items: [
        {
          uid: 'network-7', source: 'network', target: '核心交换机', rule: 'Device Down',
          severity: 'critical', status: 'pending', timestamp: '2026-12-24T01:00:00Z',
          message: '设备失联', ack_endpoint: '/api/admin/nms/alerts/7/ack',
        },
        {
          uid: 'client-CL-1-offline', source: 'client', target: 'DESKTOP-FURNACE',
          rule: '终端离线', severity: 'critical', status: 'acknowledged',
          timestamp: '2026-12-24T00:59:00Z', message: '终端离线',
          ack_note: '已通知', ack_endpoint: '/api/admin/alerts/CL-1/offline/ack',
        },
      ],
      total: 2,
      counts: { network: 1, client: 1, pending: 1, acknowledged: 1 },
    };
    const ops = {
      down_ports: {
        items: [{ id: 10, device_id: 1, name: 'GE1/0/1', description: '', admin_status: 'up', oper_status: 'down', speed_bps: 1_000_000_000, device_name: '核心交换机', device_ip: '10.100.10.1', category: 'link_down' }],
        attention: 1, idle_suppressed: 1744, include_idle: false, by_device: [{ device: '核心交换机', count: 1 }],
      },
      unlinked_devices: [{ id: 3, name: '候选交换机', mgmt_ip: '10.100.10.3', serial: '', vendor: '', model: '', system_name: '', status: 'up', ipam_notes: '', last_polled_at: '', serial_missing: true, suspect_non_network: false, asset_candidate: 'AST-2' }],
      reconciliation: { unlinked: 1, serial_missing: 1, suspect_non_network: 0, overrides: 0, duplicate_asset: [], serial_mismatch: 0, ipam_hint_unlinked: 0 },
    };
    const api = vi.fn((path) => {
      if (path === '/api/admin/nms/overview') return Promise.resolve(overview);
      if (path.startsWith('/api/admin/nms/unified-alerts')) return Promise.resolve(unified);
      if (path.startsWith('/api/admin/nms/operations')) return Promise.resolve(ops);
      if (path.startsWith('/api/admin/nms/high-utilization')) return Promise.resolve({ items: [], total: 0, candidates: 60, fetched: 60, threshold: 70 });
      return Promise.resolve({});
    });
    render(<NmsPage api={api} params={{ tab: 'reconcile' }} />);
    expect(await screen.findByText('核心交换机')).toBeInTheDocument();
    expect(screen.getByText('DESKTOP-FURNACE')).toBeInTheDocument();
    expect(screen.getByText('网络设备')).toBeInTheDocument();
    expect(screen.getByText('终端代理')).toBeInTheDocument();
    expect(screen.getByText(/统一告警 2 条（网络 1 \/ 终端 1）/)).toBeInTheDocument();
    expect(screen.getByText(/需关注 Down 口 1 个/)).toBeInTheDocument();
    expect(screen.getByText(/未关联资产 1 台/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: /Down 端口/ }));
    expect(await screen.findByText('已折叠空闲预留口 1744 个')).toBeInTheDocument();
    expect(screen.getByText('链路中断')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: /资产对账/ }));
    expect(await screen.findByText(/候选资产 AST-2/)).toBeInTheDocument();
  });
});
