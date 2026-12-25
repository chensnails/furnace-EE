import React from 'react';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import DiscoveryTab from './DiscoveryTab';

afterEach(cleanup);

describe('DiscoveryTab（NMS 网段发现）', () => {
  it('展示候选网段与ARP统计，并可从后端触发回填', async () => {
    const api = vi.fn((path, options) => {
      if (String(path).startsWith('/api/admin/nms/subnets?')) {
        return Promise.resolve({
          source: { networks: 3, addresses: 2, arp: 3, cached: false, fetched_at: '2026-12-25T15:00:00Z' },
          summary: {
            nms_total: 3, ipam_total: 1, matched: 1, new: 1, filtered: 1,
            ipam_only: 1, arp_fillable: 2, arp_unallocated: 1,
          },
          items: [
            { cidr: '192.168.16.0/24', status: 'new', reason: '', arp_hosts: 2, interface_addresses: 1, capacity: 254, device_ids: [1], overlap_cidrs: [], sample_interface_ip: '192.168.16.1' },
            { cidr: '10.100.10.0/24', status: 'matched', reason: '', arp_hosts: 1, interface_addresses: 1, capacity: 254, device_ids: [1], overlap_cidrs: [], sample_interface_ip: '10.100.10.1' },
            { cidr: '127.0.0.0/8', status: 'filtered', reason: 'loopback', arp_hosts: 0, interface_addresses: 1, capacity: 16777214, device_ids: [], overlap_cidrs: [], sample_interface_ip: '127.0.0.1' },
          ],
          ipam_only: [{ cidr: '10.100.50.0/24' }],
        });
      }
      if (path === '/api/admin/nms/arp/backfill' && options?.method === 'POST') {
        return Promise.resolve({ mac_filled: 2, status_allocated: 1, ambiguous: 0, conflicting: 0, truncated: false });
      }
      return Promise.resolve({});
    });
    const onChanged = vi.fn();
    render(<DiscoveryTab api={api} networks={[{ cidr: '10.100.50.0/24', name: 'guest-wifi' }]} onChanged={onChanged} />);
    expect(await screen.findByText('192.168.16.0/24')).toBeInTheDocument();
    expect(screen.getByText('待导入 1')).toBeInTheDocument();
    expect(screen.getByText('ARP 可补 MAC 2')).toBeInTheDocument();
    expect(screen.getByText(/10\.100\.50\.0\/24 guest-wifi/)).toBeInTheDocument();
    expect(screen.getByText(/需过滤 · 回环地址/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /ARP 回填 MAC/ }));
    expect(await screen.findByText(/ARP 回填完成/)).toBeInTheDocument();
    expect(onChanged).toHaveBeenCalled();
  });
});
