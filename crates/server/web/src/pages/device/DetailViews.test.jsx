import React from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { HardwareView, NetworkView, OverviewView, TelemetryView } from './DetailViews';

afterEach(cleanup);

describe('设备详情兼容性', () => {
  it('按设备展示显示器和网卡，并保留零值', () => {
    render(<HardwareView hardware={{ displays: [{ name: '显示器 A', serial: 'ABC' }], network: [{ name: 'WLAN', connected: false, speed_mbps: 0, ip_addresses: ['10.0.0.1'] }] }} />);
    expect(screen.getByText('显示器 · 显示器 A')).toBeInTheDocument();
    expect(screen.getByText('ABC')).toBeInTheDocument();
    expect(screen.getByText('网络适配器 · WLAN')).toBeInTheDocument();
    expect(screen.getByText('10.0.0.1')).toBeInTheDocument();
    expect(screen.getByText('0 Mbps')).toBeInTheDocument();
  });
  it('概况突出当前状态和资源压力，运行信息不重复展示连接状态', () => {
    render(<OverviewView current={{ client_id: 'c1', hostname: 'PC-01', client_kind: 'probe', last_seen: '2026-01-01T00:00:00Z', cpu_percent: 81, memory_percent: 42 }} snapshots={[]} />);
    expect(screen.getByText('连接状态')).toBeInTheDocument();
    expect(screen.getByText('CPU 使用率')).toBeInTheDocument();
    expect(screen.getByLabelText('81.0%，高负载，超过 80%')).toBeInTheDocument();
    expect(screen.getAllByText('最近上报')).toHaveLength(1);
    expect(screen.getByText('设备身份')).toBeInTheDocument();
    expect(screen.getByText('运行状态')).toBeInTheDocument();
  });
  it('硬件采集异常在摘要处给出需关注的项目', () => {
    render(<HardwareView hardware={{ collection_status: [{ section: '显示器', state: 'failed' }], errors: [{ section: '显示器', message: '读取失败' }] }} />);
    expect(screen.getByRole('alert')).toHaveTextContent('1 个采集项目需关注');
    expect(screen.getByText(/显示器：采集失败/)).toBeInTheDocument();
  });
  it('显示 Windows 存储可靠性补充指标并明确来源', () => {
    render(<HardwareView hardware={{ disks: [{ model: 'Disk A', health_detail: { source: 'Windows 存储可靠性计数器', temperature_celsius: 41, temperature_max_celsius: 70, wear_percent: 25, life_left_percent: 75, read_errors_uncorrected: 0, write_errors_uncorrected: 1 } }] }} />);
    fireEvent.click(screen.getByRole('button', { name: /磁盘健康 · Disk A/ }));
    expect(screen.getByText('SMART 与系统健康计数')).toBeInTheDocument();
    expect(screen.getByText('Windows 存储可靠性计数器')).toBeInTheDocument();
    expect(screen.getByText('未修正读取错误')).toBeInTheDocument();
    expect(screen.getByText('70 °C')).toBeInTheDocument();
  });
  it('离线旧版数据标记为过期，缺失网络数据显示空状态', () => {
    render(<TelemetryView samples={[{ received_at: '2020-01-01T00:00:00Z', payload: { collected_at: '2020-01-01T00:00:00Z', cpu: { usage_percent: 0 }, memory: {}, network: [] } }]} current={{ last_seen: '2020-01-01T00:00:00Z' }} range="recent" setRange={() => {}} />);
    expect(screen.getByText('显示最近一次采样，数据可能已过期')).toBeInTheDocument();
    expect(screen.getByText('暂无实时网络接口数据')).toBeInTheDocument();
  });
  it('网络在线率与 Ping 成功率只显示数值，延迟仍保留趋势图', () => {
    render(<NetworkView data={{ total_ticks: 10, online_ticks: 9, pings: [
      { target: 'server', success: true, latency_ms: 4, observed_at: '2026-01-01T00:00:00Z' },
      { target: 'server', success: false, latency_ms: null, observed_at: '2026-01-01T00:01:00Z' },
    ], samples: [], wifi: [] }} period="day" setPeriod={() => {}} />);
    expect(screen.getByText('90.0%')).toBeInTheDocument();
    expect(screen.getByText('服务器 · 1 / 2 次成功')).toBeInTheDocument();
    expect(screen.getByText('Ping 成功率')).toBeInTheDocument();
    expect(screen.getByText('Ping 延迟')).toBeInTheDocument();
    expect(screen.queryByText('Ping 连通率图表')).not.toBeInTheDocument();
    expect(screen.queryByText('设备在线率图表')).not.toBeInTheDocument();
  });
});
