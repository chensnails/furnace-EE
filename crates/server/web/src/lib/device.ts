import { ONLINE_MS } from './constants';

export interface DeviceRecord {
  client_id: string;
  hostname?: string;
  note?: string;
  manufacturer?: string;
  model?: string;
  os_name?: string;
  app_version?: string;
  client_kind?: string;
  last_seen?: string;
  cpu_percent?: number | null;
  memory_percent?: number | null;
  snapshot_count?: number;
  part_change_versions?: number;
  ip_addresses?: string[];
  mac_addresses?: string[];
  groups?: { id: number | string; name: string; color?: string }[];
  tags?: { id: number | string; name: string; color?: string }[];
  [key: string]: unknown;
}

export function isOnline(device: { last_seen?: string }): boolean {
  return Date.now() - new Date(device.last_seen || 0).valueOf() <= ONLINE_MS;
}

export interface DeviceFilters {
  query: string;
  status: string;
  groupFilter: string;
  tagFilter: string;
  osFilter: string;
  changeFilter: string;
  snapshotMatches: Set<string>;
}

export function filterDevices(devices: DeviceRecord[], filters: DeviceFilters): DeviceRecord[] {
  const keyword = filters.query.trim().toLowerCase();
  return devices.filter((device) => {
    if (keyword) {
      const text = `${device.note ?? ''} ${device.hostname ?? ''} ${device.manufacturer ?? ''} ${device.model ?? ''} ${device.client_id} ${device.os_name ?? ''} ${device.ip_addresses?.join(' ') ?? ''} ${device.mac_addresses?.join(' ') ?? ''}`.toLowerCase();
      if (!text.includes(keyword) && !filters.snapshotMatches.has(device.client_id)) return false;
    }
    if (filters.groupFilter !== 'all' && !device.groups?.some((group) => String(group.id) === filters.groupFilter)) return false;
    if (filters.tagFilter !== 'all' && !device.tags?.some((tag) => String(tag.id) === filters.tagFilter)) return false;
    if (filters.osFilter !== 'all' && device.os_name !== filters.osFilter) return false;
    if (filters.changeFilter !== 'all') {
      const changed = (device.part_change_versions ?? 0) > 0;
      if (filters.changeFilter === 'changed' ? !changed : changed) return false;
    }
    if (filters.status === 'online') return isOnline(device);
    if (filters.status === 'offline') return !isOnline(device);
    return true;
  });
}

export function sortDevices(devices: DeviceRecord[], sort: string, favorites: Set<string>): DeviceRecord[] {
  const list = devices.slice();
  if (sort === 'name') list.sort((left, right) => (left.note || left.hostname || '').localeCompare(right.note || right.hostname || '', 'zh-CN'));
  else if (sort === 'online') list.sort((left, right) => Number(isOnline(right)) - Number(isOnline(left)));
  else if (sort === 'snapshots') list.sort((left, right) => (right.snapshot_count ?? 0) - (left.snapshot_count ?? 0));
  else if (sort === 'cpu') list.sort((left, right) => (right.cpu_percent ?? 0) - (left.cpu_percent ?? 0));
  else if (sort === 'memory') list.sort((left, right) => (right.memory_percent ?? 0) - (left.memory_percent ?? 0));
  if (sort === 'favorite') list.sort((left, right) => Number(favorites.has(right.client_id)) - Number(favorites.has(left.client_id)));
  return list;
}
