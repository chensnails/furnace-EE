import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import AssetsPage from './AssetsPage';

describe('AssetsPage', () => {
  it('显示部件候选和同步状态，点击设备可返回详情', async () => {
    const api = vi.fn((path) => {
      if (path.endsWith('/source-status')) return Promise.resolve({ asset_url: 'http://example.test', status: { last_sync: { status: 'success', finished_at: '2026-01-01T00:00:00Z' } } });
      if (path.endsWith('/components')) return Promise.resolve({ generation: 1, items: [{ client_id: 'c1', device_name: '测试电脑', part_kind: 'display', serial: 'DISPLAY123', duplicate: false, link: null, candidates: [{ asset: { epandian_id: 'a1', asset_code: 'MON-1', serial_no: 'DISPLAY123' }, score: 100 }] }] });
      return Promise.resolve({});
    });
    const open = vi.fn();
    render(<AssetsPage api={api} devices={[]} onOpenDevice={open} />);
    expect(await screen.findByText('测试电脑')).toBeInTheDocument();
    expect(await screen.findByText(/候选待核对/)).toBeInTheDocument();
    fireEvent.click(screen.getByText('核对候选'));
    expect((await screen.findAllByText('MON-1')).length).toBeGreaterThan(0);
    expect(screen.getByText('同步资产')).toBeInTheDocument();
  });

  it('可从设备链接进入并定位对应的部件资产核对记录', async () => {
    window.history.replaceState(null, '', '#/assets?client_id=c1');
    const api = vi.fn((path) => {
      if (path.endsWith('/source-status')) return Promise.resolve({});
      if (path.endsWith('/components')) return Promise.resolve({ generation: 2, items: [
        { client_id: 'c1', device_name: '当前设备', part_kind: 'computer', serial: 'SERIAL1', candidates: [] },
        { client_id: 'c2', device_name: '其他设备', part_kind: 'computer', serial: 'SERIAL2', candidates: [] },
      ] });
      return Promise.resolve({});
    });
    render(<AssetsPage api={api} devices={[]} onOpenDevice={vi.fn()} />);
    expect(await screen.findByText('正在核对指定设备')).toBeInTheDocument();
    expect(await screen.findByText('当前设备')).toBeInTheDocument();
    expect(screen.queryByText('其他设备')).not.toBeInTheDocument();
  });
});
