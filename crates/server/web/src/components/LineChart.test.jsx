import React from 'react';
import { act, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import LineChart from './LineChart';

const series = [
  { name: 'CPU', color: '#6bbcff', values: [{ time: '2026-12-16T01:00:00Z', value: 12.5 }, { time: '2026-12-16T01:05:00Z', value: 40 }] },
  { name: '内存', color: '#a78bfa', values: [{ time: '2026-12-16T01:00:00Z', value: 55 }, { time: '2026-12-16T01:05:00Z', value: 60 }] },
];

describe('LineChart 可访问性', () => {
  it('提供图表摘要与可展开数据表', () => {
    render(<LineChart title="资源趋势" series={series} unit="%" />);
    expect(screen.getByRole('img', { name: /资源趋势/ })).toBeInTheDocument();
    expect(screen.getByText(/图表摘要：资源趋势/)).toBeInTheDocument();
    expect(screen.getByText(/CPU最新 40\.0%/)).toBeInTheDocument();

    const summary = screen.getByText(/查看数据表/);
    expect(summary.closest('details')).not.toBeNull();
    expect(screen.getByRole('table', { name: '资源趋势 采样数据表' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: 'CPU（%）' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '内存（%）' })).toBeInTheDocument();
    expect(screen.getByText('12.5')).toBeInTheDocument();
    expect(screen.getByText('60.0')).toBeInTheDocument();
  });

  it('将空值显示为空档，空序列不会导致图表崩溃', () => {
    const { container } = render(<LineChart title="网络" series={[{ name: '上传', values: [{time:'2026-12-16T01:00:00Z',value:null}] }, { name:'下载', values:[{time:'2026-12-16T01:00:00Z',value:5}] }]} unit="MB" />);
    expect(screen.getByRole('img', { name: /上传 —/ })).toBeInTheDocument();
    expect(container.querySelectorAll('polyline')).toHaveLength(1);
  });

  it('按真实时间间隔定位并在长时间断档处分段', () => {
    const values = [0, 30, 60, 600].map((seconds, index) => ({ time: new Date(Date.UTC(2026, 11, 16, 1, 0, seconds)).toISOString(), value: index + 1 }));
    const { container } = render(<LineChart title="磁盘" points={values} />);
    const lines = container.querySelectorAll('polyline');
    expect(lines).toHaveLength(2);
    const positions = lines[0].getAttribute('points').split(' ').map((point) => Number(point.split(',')[0]));
    expect(positions[1] - positions[0]).toBeCloseTo(37.2, 1);
    expect(positions[2] - positions[1]).toBeCloseTo(37.2, 1);
  });

  it('按容器宽度更新绘图区，窗口尺寸变化时同步重排', async () => {
    const original = HTMLElement.prototype.getBoundingClientRect;
    let measuredWidth = 1440;
    let resizeCallback;
    vi.stubGlobal('ResizeObserver', class ResizeObserverMock {
      constructor(callback) { resizeCallback = callback; }
      observe() {}
      disconnect() {}
    });
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function measure() {
      if (this.classList?.contains('chart-canvas')) return { width: measuredWidth, height: 280, top: 0, left: 0, right: measuredWidth, bottom: 280, x: 0, y: 0, toJSON() {} };
      return original.call(this);
    });
    const { container } = render(<LineChart title="响应式图表" points={series[0].values} />);
    expect(container.querySelector('.line-chart')).toHaveAttribute('viewBox', '0 0 1440 212');
    measuredWidth = 520;
    act(() => resizeCallback());
    expect(container.querySelector('.line-chart')).toHaveAttribute('viewBox', '0 0 520 212');
  });
});
