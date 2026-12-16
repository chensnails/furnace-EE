import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { filterDevices, isOnline, sortDevices, type DeviceRecord } from './device';

const NOW = new Date('2026-12-16T10:00:00Z').valueOf();

function device(overrides: Partial<DeviceRecord>): DeviceRecord {
  return {
    client_id: 'id',
    hostname: 'host',
    os_name: 'Windows 11',
    last_seen: new Date(NOW - 10_000).toISOString(),
    cpu_percent: 10,
    memory_percent: 20,
    part_change_versions: 0,
    snapshot_count: 1,
    ...overrides,
  };
}

const baseFilters = { query: '', status: 'all', groupFilter: 'all', tagFilter: 'all', osFilter: 'all', changeFilter: 'all', snapshotMatches: new Set<string>() };

describe('设备过滤与排序', () => {
  beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(NOW); });
  afterEach(() => { vi.useRealTimers(); });

  it('isOnline 以 120 秒为界', () => {
    expect(isOnline(device({}))).toBe(true);
    expect(isOnline(device({ last_seen: new Date(NOW - 121_000).toISOString() }))).toBe(false);
  });

  it('按关键词、状态、分组、标签、系统与部件变更过滤', () => {
    const devices = [
      device({ client_id: 'a', hostname: '财务-01', os_name: 'Windows 10', groups: [{ id: 1, name: '财务' }], tags: [{ id: 2, name: '重点' }], part_change_versions: 2 }),
      device({ client_id: 'b', hostname: '研发-02', os_name: 'Windows 11', last_seen: new Date(NOW - 600_000).toISOString() }),
    ];
    expect(filterDevices(devices, { ...baseFilters, query: '财务' }).map((item) => item.client_id)).toEqual(['a']);
    expect(filterDevices(devices, { ...baseFilters, status: 'offline' }).map((item) => item.client_id)).toEqual(['b']);
    expect(filterDevices(devices, { ...baseFilters, groupFilter: '1' }).map((item) => item.client_id)).toEqual(['a']);
    expect(filterDevices(devices, { ...baseFilters, tagFilter: '2' }).map((item) => item.client_id)).toEqual(['a']);
    expect(filterDevices(devices, { ...baseFilters, osFilter: 'Windows 11' }).map((item) => item.client_id)).toEqual(['b']);
    expect(filterDevices(devices, { ...baseFilters, changeFilter: 'changed' }).map((item) => item.client_id)).toEqual(['a']);
    expect(filterDevices(devices, { ...baseFilters, changeFilter: 'unchanged' }).map((item) => item.client_id)).toEqual(['b']);
  });

  it('历史快照搜索命中的设备保留在结果中', () => {
    const devices = [device({ client_id: 'x', hostname: 'alpha' }), device({ client_id: 'y', hostname: 'beta' })];
    const result = filterDevices(devices, { ...baseFilters, query: '未出现在字段里的软件', snapshotMatches: new Set(['y']) });
    expect(result.map((item) => item.client_id)).toEqual(['y']);
  });

  it('排序不修改原数组并支持收藏优先', () => {
    const devices = [device({ client_id: 'a', note: 'B', cpu_percent: 50 }), device({ client_id: 'b', note: 'A', cpu_percent: 80 })];
    expect(sortDevices(devices, 'name', new Set()).map((item) => item.client_id)).toEqual(['b', 'a']);
    expect(sortDevices(devices, 'cpu', new Set()).map((item) => item.client_id)).toEqual(['b', 'a']);
    expect(sortDevices(devices, 'favorite', new Set(['a'])).map((item) => item.client_id)).toEqual(['a', 'b']);
    expect(devices.map((item) => item.client_id)).toEqual(['a', 'b']);
  });
});
