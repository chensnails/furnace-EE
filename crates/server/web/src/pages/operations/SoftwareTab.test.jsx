import React from 'react';
import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import SoftwareTab from './SoftwareTab';

describe('SoftwareTab', () => {
  it('渲染软件基线与核验结果表格（含分页）', async () => {
    const api = vi.fn((path) => {
      if (path === '/api/software') return Promise.resolve({ items: [{ name: 'Furnace Agent', version: '2.0.5', publisher: 'Furnace', devices: 3, versions: ['2.0.5'] }] });
      if (path === '/api/admin/software-baselines') return Promise.resolve({ items: [{ id: 1, name: '办公终端标准', mode: 'required', program_name: 'Furnace Agent', required_version: '2.0.5' }] });
      if (path === '/api/admin/software-baselines/results') return Promise.resolve({ items: [{ id: 1, name: '办公终端标准', mode: 'required', program_name: 'Furnace Agent', required_version: '2.0.5', summary: { compliant: 1, noncompliant: 0, unknown: 0 }, devices: [{ client_id: 'c1', name: 'PC-1', status: 'compliant', reason: '已安装', versions: ['2.0.5'], snapshot_at: '2026-12-16T01:00:00Z' }] }] });
      return Promise.resolve({});
    });
    render(<SoftwareTab api={api} />);
    expect(await screen.findByText('Furnace Agent')).toBeInTheDocument();
    expect(await screen.findByText('基线核验结果')).toBeInTheDocument();
    expect(await screen.findByText('PC-1')).toBeInTheDocument();
    expect(screen.queryByText(/显示第 1-1 条，共 1 条/)).not.toBeInTheDocument();
  });
});
