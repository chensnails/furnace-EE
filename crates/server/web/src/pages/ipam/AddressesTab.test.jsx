import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup } from '@testing-library/react';
import AddressesTab from './AddressesTab';

afterEach(cleanup);

describe('AddressesTab（IP 台账联动）', () => {
  it('优先使用后端返回的设备、资产使用人与证据来源，并带出深链搜索词', async () => {
    const now = new Date().toISOString();
    const api = vi.fn((path) => {
      if (String(path).startsWith('/api/admin/ipam/addresses?')) {
        return Promise.resolve({
          total: 1,
          items: [{
            id: 1, address: '10.0.0.8', network_id: 1, network: '10.0.0.0/24', status: 'allocated',
            hostname: 'pc-01', owner: '张三', mac: 'AA:BB:CC:DD:EE:FF', probe_method: 'icmp', updated_at: now,
            link: {
              client_id: 'c1', device_name: '财务电脑', online: true, source: 'agent', last_seen: now,
              asset_code: 'PC-1', asset_user: '李四', asset_epandian_id: 'a1',
            },
          }],
        });
      }
      return Promise.resolve({});
    });
    const onOpenDevice = vi.fn();
    render(
      <AddressesTab
        api={api}
        networks={[]}
        networkId="all"
        onNetworkChange={() => {}}
        version={0}
        conflicts={[]}
        findDevice={() => undefined}
        onOpenDevice={onOpenDevice}
        search="10.0.0.8"
        onChanged={() => {}}
      />,
    );
    expect(await screen.findByText('财务电脑')).toBeInTheDocument();
    expect(screen.getByText(/使用人 李四/)).toBeInTheDocument();
    expect(screen.getByText(/资产 PC-1/)).toBeInTheDocument();
    expect(screen.getByText(/设备上报/)).toBeInTheDocument();
    expect(screen.getByText('在线')).toBeInTheDocument();
    const listCall = api.mock.calls.map(([path]) => String(path)).find((path) => path.startsWith('/api/admin/ipam/addresses?'));
    expect(listCall).toContain('search=10.0.0.8');
    fireEvent.click(screen.getByText('财务电脑'));
    expect(onOpenDevice).toHaveBeenCalledWith('c1');
  });

  it('点击 IP 旁的定位按钮可跳转到该地址的接入位置', async () => {
    const now = new Date().toISOString();
    const api = vi.fn((path) => {
      if (String(path).startsWith('/api/admin/ipam/addresses?')) {
        return Promise.resolve({
          total: 1,
          items: [{
            id: 2, address: '10.100.137.46', network_id: 1, network: '10.100.136.0/22', status: 'allocated',
            hostname: '', owner: '', mac: '6c:0b:5e:45:10:e5', probe_method: '', updated_at: now,
          }],
        });
      }
      return Promise.resolve({});
    });
    const onOpenAccess = vi.fn();
    render(
      <AddressesTab
        api={api}
        networks={[]}
        networkId="all"
        onNetworkChange={() => {}}
        version={0}
        conflicts={[]}
        findDevice={() => undefined}
        onOpenAccess={onOpenAccess}
        onChanged={() => {}}
      />,
    );
    expect(await screen.findByText('10.100.137.46')).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText('查看 10.100.137.46 的接入端口'));
    expect(onOpenAccess).toHaveBeenCalledWith('10.100.137.46');
  });
});
