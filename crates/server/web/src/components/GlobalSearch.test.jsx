import React from 'react';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import GlobalSearch from './GlobalSearch';

afterEach(cleanup);

describe('GlobalSearch（顶栏全局搜索）', () => {
  it('按输入分组返回设备、资产与 IP，选择后触发对应深链跳转', async () => {
    const api = vi.fn(() => Promise.resolve({
      devices: [{ client_id: 'c1', name: '财务电脑', hostname: 'pc-01', online: true, ip_addresses: ['10.0.0.8'] }],
      assets: [{ epandian_id: 'a1', asset_name: '主力笔记本', asset_code: 'PC-1', serial_no: 'SN12345678' }],
      addresses: [{ id: 1, address: '10.0.0.8', network: '10.0.0.0/24', status: 'allocated', link: { device_name: '财务电脑', asset_code: 'PC-1' } }],
    }));
    const onOpenDevice = vi.fn();
    const onOpenAsset = vi.fn();
    const onOpenAddress = vi.fn();
    render(<GlobalSearch api={api} onOpenDevice={onOpenDevice} onOpenAsset={onOpenAsset} onOpenAddress={onOpenAddress} />);

    fireEvent.change(screen.getByLabelText('全局搜索'), { target: { value: '10.0.0.8' } });
    expect(await screen.findByText('主力笔记本')).toBeInTheDocument();
    await waitFor(() => expect(api).toHaveBeenCalledWith('/api/admin/search?q=10.0.0.8', expect.anything()));
    expect(screen.getByText('设备')).toBeInTheDocument();
    expect(screen.getByText('资产')).toBeInTheDocument();
    expect(screen.getByText('IP')).toBeInTheDocument();

    fireEvent.click(screen.getByText('主力笔记本'));
    expect(onOpenAsset).toHaveBeenCalledWith('a1');
    expect(onOpenDevice).not.toHaveBeenCalled();
    expect(onOpenAddress).not.toHaveBeenCalled();
  });
});
