import React from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import LinkagePage from './LinkagePage';

describe('LinkagePage（联动异常）', () => {
  const openItem = {
    id: 7,
    kind: 'ip_conflict',
    severity: 'warning',
    subject_type: 'address',
    subject_id: '192.168.56.1',
    subject_name: '192.168.56.1',
    detail: { address: '192.168.56.1', clients: ['c1', 'c2'], client_names: ['PC1', 'PC2'] },
    status: 'open',
    first_seen: '2026-12-22T00:00:00Z',
    last_seen: '2026-12-22T01:00:00Z',
  };

  it('默认展示待处理异常并支持忽略', async () => {
    const api = vi.fn((path) => {
      if (path.includes('/ignore')) return Promise.resolve({ ok: true });
      return Promise.resolve({ items: [openItem] });
    });
    render(<LinkagePage api={api} />);
    expect(await screen.findByText('同一 IP 被多台设备同时观测')).toBeInTheDocument();
    expect(screen.getByText('设备：PC1、PC2')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: '192.168.56.1' })).toHaveAttribute('href', '#/ipam?tab=addresses&search=192.168.56.1');
    fireEvent.click(screen.getByRole('button', { name: /忽\s*略/ }));
    await waitFor(() => expect(api).toHaveBeenCalledWith(
      '/api/admin/linkage/anomalies/7/ignore',
      expect.objectContaining({ method: 'POST' }),
    ));
  });

  it('切换已忽略后展示恢复按钮并调用恢复接口', async () => {
    const api = vi.fn((path) => {
      if (path.includes('/reopen')) return Promise.resolve({ ok: true });
      if (path.includes('status=ignored')) return Promise.resolve({ items: [{ ...openItem, status: 'ignored' }], total: 1 });
      return Promise.resolve({ items: [], total: 0 });
    });
    render(<LinkagePage api={api} />);
    expect(await screen.findByText('当前没有待处理的联动异常')).toBeInTheDocument();
    fireEvent.click(screen.getAllByText('已忽略')[0]);
    expect(await screen.findByRole('button', { name: /恢\s*复/ })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /恢\s*复/ }));
    await waitFor(() => expect(api).toHaveBeenCalledWith(
      '/api/admin/linkage/anomalies/7/reopen',
      expect.objectContaining({ method: 'POST' }),
    ));
  });

  it('已恢复异常不提供忽略或重新检查且总数按后端真实值展示', async () => {
    const api = vi.fn((path) => {
      if (path.includes('status=resolved')) {
        return Promise.resolve({ items: [{ ...openItem, status: 'resolved' }], total: 12, limit: 1, truncated: true });
      }
      return Promise.resolve({ items: [], total: 0 });
    });
    render(<LinkagePage api={api} />);
    expect(await screen.findByText('当前没有待处理的联动异常')).toBeInTheDocument();
    fireEvent.click(screen.getAllByText('已恢复')[0]);
    expect(await screen.findByText('共 12 条（仅显示前 1 条）')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /忽\s*略/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /重新检查/ })).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: '查看对象' })).toBeInTheDocument();
  });
});
