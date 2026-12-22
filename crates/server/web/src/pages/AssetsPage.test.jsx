import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import AssetsPage from './AssetsPage';

describe('AssetsPage（资产系统）', () => {
  it('默认展示资产大屏的指标与分布看板', async () => {
    const api = vi.fn((path) => {
      if (path.includes('/it-assets/dashboard')) {
        return Promise.resolve({
          total: 12, used: 8, normal: 9, unassigned: 4,
          categories: [{ name: '笔记本', value: 7 }, { name: '显示器', value: 5 }],
          asset_statuses: [], brands: [], device_statuses: [], departments: [], locations: [], purchase_years: [],
        });
      }
      if (path.includes('/it-assets/stats')) return Promise.resolve({ asset_count: 12, configured: true, schedule: '每天 08:00（Asia/Shanghai）' });
      return Promise.resolve({});
    });
    render(<AssetsPage api={api} devices={[]} onOpenDevice={vi.fn()} params={{}} />);
    expect(await screen.findByText('IT 资产总数')).toBeInTheDocument();
    expect(await screen.findByText('资产分类分布')).toBeInTheDocument();
    expect((await screen.findAllByText('笔记本')).length).toBeGreaterThan(0);
    expect(screen.getByText('待分配')).toBeInTheDocument();
  });

  it('资产查询支持列表与详情抽屉', async () => {
    const row = { epandian_id: 'a1', asset_name: '测试笔记本', asset_code: 'PC-1', category: '笔记本', serial_no: 'SN001', user_name: '张三', user_department: '信息部', sync_presence: 'present' };
    const api = vi.fn((path) => {
      if (path.includes('/it-assets/filters')) {
        return Promise.resolve({ categories: ['笔记本'], brands: ['联想'], asset_statuses: ['领用'], device_statuses: ['正常'], departments: ['信息部'], locations: ['总部/三楼'] });
      }
      if (path.includes('/it-assets/assets/a1')) return Promise.resolve({ ...row, raw: { id: 'a1' } });
      if (path.includes('/it-assets/assets?')) return Promise.resolve({ total: 1, generation: 3, items: [row] });
      return Promise.resolve({});
    });
    render(<AssetsPage api={api} devices={[]} onOpenDevice={vi.fn()} params={{ tab: 'query' }} />);
    const name = await screen.findByText('测试笔记本');
    expect(screen.getByText('PC-1')).toBeInTheDocument();
    fireEvent.click(name);
    expect(await screen.findByText('基本信息')).toBeInTheDocument();
    expect(await screen.findByText('使用与位置')).toBeInTheDocument();
    expect(screen.getByText('原始数据（易盘点返回）')).toBeInTheDocument();
  });

  it('部件关联保留候选核对与同步状态', async () => {
    const api = vi.fn((path) => {
      if (path.endsWith('/source-status')) return Promise.resolve({ asset_url: null, status: { last_sync: { status: 'success', finished_at: '2026-01-01T00:00:00Z' }, schedule: '每天 08:00（Asia/Shanghai）', configured: true } });
      if (path.endsWith('/components')) return Promise.resolve({
        generation: 1,
        items: [{ client_id: 'c1', device_name: '测试电脑', part_kind: 'display', serial: 'DISPLAY123', duplicate: false, link: null, candidates: [{ asset: { epandian_id: 'a1', asset_code: 'MON-1', serial_no: 'DISPLAY123' }, score: 100 }] }],
      });
      return Promise.resolve({});
    });
    render(<AssetsPage api={api} devices={[]} onOpenDevice={vi.fn()} params={{ tab: 'components' }} />);
    expect(await screen.findByText('测试电脑')).toBeInTheDocument();
    expect(await screen.findByText(/候选待核对/)).toBeInTheDocument();
    fireEvent.click(screen.getByText('核对候选'));
    expect((await screen.findAllByText('MON-1')).length).toBeGreaterThan(0);
    expect(screen.getByText('同步资产')).toBeInTheDocument();
  });

  it('从设备链接进入时定位到部件资产核对记录', async () => {
    const api = vi.fn((path) => {
      if (path.endsWith('/source-status')) return Promise.resolve({ status: {} });
      if (path.endsWith('/components')) return Promise.resolve({
        generation: 2,
        items: [
          { client_id: 'c1', device_name: '当前设备', part_kind: 'computer', serial: 'SERIAL1', candidates: [] },
          { client_id: 'c2', device_name: '其他设备', part_kind: 'computer', serial: 'SERIAL2', candidates: [] },
        ],
      });
      return Promise.resolve({});
    });
    render(<AssetsPage api={api} devices={[]} onOpenDevice={vi.fn()} params={{ client_id: 'c1' }} />);
    expect(await screen.findByText('正在核对指定设备')).toBeInTheDocument();
    expect(await screen.findByText('当前设备')).toBeInTheDocument();
    expect(screen.queryByText('其他设备')).not.toBeInTheDocument();
  });

  it('资产查询显示关联设备、当前 IP 与在线状态，详情展示设备与网络', async () => {
    const now = new Date().toISOString();
    const row = {
      epandian_id: 'a1', asset_name: '联动笔记本', asset_code: 'PC-9', serial_no: 'SN12345678', user_name: '李四', sync_presence: 'present',
      linkage: { client_id: 'c1', device_name: '财务电脑', online: true, state: 'suggested', source: 'auto', confidence: 100, ip: '10.0.0.8' },
    };
    const api = vi.fn((path) => {
      if (path.includes('/it-assets/filters')) return Promise.resolve({});
      if (path.includes('/it-assets/assets/a1')) {
        return Promise.resolve({
          ...row,
          linkage: {
            devices: [{
              client_id: 'c1', device_name: '财务电脑', online: true, scope: 'host', part_kind: 'computer',
              source: 'auto', state: 'suggested', confidence: 100, user_name: '王五', user_mismatch: true,
              current_ips: [{ address: '10.0.0.8' }], last_seen: now,
            }],
            anomalies: [{ id: 7, kind: 'asset_user_mismatch', severity: 'info', detail: { asset_user: '李四', device_user: '王五' } }],
          },
        });
      }
      if (path.includes('/it-assets/assets?')) return Promise.resolve({ total: 1, generation: 1, items: [row] });
      return Promise.resolve({});
    });
    const onOpenDevice = vi.fn();
    render(<AssetsPage api={api} devices={[]} onOpenDevice={onOpenDevice} params={{ tab: 'query' }} />);
    expect(await screen.findByText('联动笔记本')).toBeInTheDocument();
    expect(screen.getByText('10.0.0.8')).toBeInTheDocument();
    expect(screen.getByText('在线', { selector: '.ant-tag' })).toBeInTheDocument();
    fireEvent.click(screen.getByText('联动笔记本'));
    expect(await screen.findByText('设备与网络')).toBeInTheDocument();
    expect(await screen.findByText('使用人与资产不一致')).toBeInTheDocument();
    expect(screen.getByText('资产使用人与设备登记使用人不一致')).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole('button', { name: '财务电脑' })[0]);
    expect(onOpenDevice).toHaveBeenCalledWith('c1');
  });

  it('深链 asset_id 自动打开资产详情并应用 q 关键字', async () => {
    const row = { epandian_id: 'a2', asset_name: '深链资产', asset_code: 'PC-2', serial_no: 'SN2', sync_presence: 'present' };
    const api = vi.fn((path) => {
      if (path.includes('/it-assets/filters')) return Promise.resolve({});
      if (path.includes('/it-assets/assets/a2')) return Promise.resolve({ ...row, linkage: { devices: [], anomalies: [] } });
      if (path.includes('/it-assets/assets?')) return Promise.resolve({ total: 1, generation: 1, items: [row] });
      return Promise.resolve({});
    });
    render(<AssetsPage api={api} devices={[]} onOpenDevice={vi.fn()} params={{ tab: 'query', asset_id: 'a2', q: '深链' }} />);
    expect(await screen.findByText('设备与网络')).toBeInTheDocument();
    const listCall = api.mock.calls.map(([path]) => String(path)).find((path) => path.startsWith('/api/admin/it-assets/assets?'));
    expect(listCall).toContain('q=');
    expect(screen.getByLabelText('搜索资产')).toHaveValue('深链');
  });
});
