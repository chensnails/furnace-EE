// IP 管理（IPAM）前后端共用的响应结构与展示枚举。

export interface IpamNetwork {
  id: number;
  cidr: string;
  name: string;
  site: string;
  vlan: string;
  description: string;
  created_at: string;
  total: number;
  used: number;
  quarantine: number;
  [key: string]: any;
}

export interface IpamAddressLink {
  client_id: string;
  device_name: string;
  online: boolean;
  mac?: string;
  adapter?: string;
  virtual?: boolean;
  source?: string;
  confidence?: number;
  state?: string;
  first_seen?: string;
  last_seen?: string;
  asset_epandian_id?: string;
  asset_code?: string;
  asset_name?: string;
  asset_user?: string;
}

export interface IpamAddress {
  id: number;
  address: string;
  network_id: number;
  network: string;
  status: string;
  hostname: string;
  owner: string;
  notes: string;
  mac: string;
  probe_method: string;
  updated_at: string;
  /** 后端联动层给出的地址绑定摘要（设备、资产使用人、证据来源与时间） */
  link?: IpamAddressLink | null;
  [key: string]: any;
}

export const BINDING_SOURCE_LABEL: Record<string, string> = {
  agent: '设备上报',
  arp: 'ARP/探测',
  manual: '人工绑定',
};

export interface IpamThreshold {
  network_id: number;
  cidr: string;
  name: string;
  threshold: number;
  [key: string]: any;
}

export interface IpamCapacityAlert {
  network_id: number;
  cidr: string;
  name: string;
  used: number;
  total: number;
  percent: number;
  threshold: number;
  [key: string]: any;
}

export interface IpamConflict {
  address: string;
  count: number;
  networks: string[];
  ids: number[];
  [key: string]: any;
}

export interface IpamSchedule {
  network_id: number;
  enabled: boolean;
  interval_minutes: number;
  max_hosts: number;
  last_run_at?: string | null;
  next_run_at: number;
  created_at: string;
  cidr: string;
  [key: string]: any;
}

export interface IpamScanTask {
  id: number;
  network_id: number;
  cidr: string;
  status: string;
  total: number;
  scanned: number;
  online: number;
  idle: number;
  skipped: number;
  truncated: boolean;
  error?: string | null;
  created_at: string;
  finished_at?: string | null;
  progress?: number;
  results?: IpamScanResult[];
  [key: string]: any;
}

export interface IpamScanResult {
  address: string;
  online: boolean;
  mac: string;
  method: string;
  [key: string]: any;
}

export interface IpamDashboard {
  networks: number;
  addresses: number;
  used: number;
  available: number;
  reserved: number;
  quarantine: number;
  utilization: number;
  by_status: Record<string, number>;
  statuses: string[];
  [key: string]: any;
}

export interface IpamOverlap {
  a: string;
  b: string;
  a_id: number;
  b_id: number;
  relationship: string;
  [key: string]: any;
}

export interface DeviceLite {
  client_id: string;
  hostname?: string;
  note?: string;
  ip_addresses?: string[];
  mac_addresses?: string[];
  [key: string]: any;
}

export const STATUS_META: Record<string, { label: string; color: string }> = {
  available: { label: '可用', color: 'green' },
  allocated: { label: '已分配', color: 'blue' },
  reserved: { label: '预留', color: 'gold' },
  quarantine: { label: '隔离', color: 'red' },
};

export const STATUS_OPTIONS = Object.entries(STATUS_META).map(([value, meta]) => ({ value, label: meta.label }));

export function statusMeta(value: string): { label: string; color: string } {
  return STATUS_META[value] || { label: value || '未知', color: 'default' };
}

export const TASK_META: Record<string, { label: string; color: string }> = {
  queued: { label: '排队中', color: 'default' },
  running: { label: '探测中', color: 'processing' },
  done: { label: '已完成', color: 'success' },
  failed: { label: '失败', color: 'error' },
};

export function taskMeta(value: string): { label: string; color: string } {
  return TASK_META[value] || { label: value || '未知', color: 'default' };
}

export const RELATIONSHIP_LABEL: Record<string, string> = {
  contains: '包含',
  contained: '被包含',
  disjoint: '无交集',
};

export function usagePercent(used: number, total: number): number {
  if (!total || total <= 0) return 0;
  return Math.round((used / total) * 1000) / 10;
}

export function methodLabel(method: string): string {
  if (!method) return '—';
  if (method === 'arp') return 'ARP';
  if (method === 'icmp') return 'ICMP';
  if (method === 'neighbor') return '邻居表';
  if (method === 'skipped') return '已跳过';
  if (method.startsWith('tcp:')) return `TCP ${method.slice(4)}`;
  return method;
}

export function importReasonLabel(reason: string): string {
  if (!reason) return '未知原因';
  if (reason === 'invalid IP') return '非法 IP';
  if (reason === 'outside network') return '不在网段内';
  if (reason === 'exists') return '地址已存在';
  if (reason.startsWith('conflict with ')) return `与其他网段冲突（${reason.slice('conflict with '.length)}）`;
  return reason;
}
