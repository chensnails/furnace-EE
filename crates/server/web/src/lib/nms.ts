// LibreNMS 集成模式的网络管理共享类型与文案。

export interface NmsSettings {
  base_url: string;
  sync_interval_sec: number;
  token_configured: boolean;
  token_masked: string;
  last_sync_at: string;
  last_sync_status: string;
  last_sync_error: string;
  server_version: string;
  server_devices: number;
  server_ports: number;
  server_sensors: number;
  encryption?: string;
  api_mode?: string;
}

export const DEFAULT_SETTINGS: NmsSettings = {
  base_url: '',
  sync_interval_sec: 300,
  token_configured: false,
  token_masked: '',
  last_sync_at: '',
  last_sync_status: 'never',
  last_sync_error: '',
  server_version: '',
  server_devices: 0,
  server_ports: 0,
  server_sensors: 0,
};

export interface NmsDevice {
  id: number;
  hostname: string;
  mgmt_ip: string;
  name: string;
  system_name: string;
  vendor: string;
  model: string;
  serial: string;
  sys_descr: string;
  sys_contact: string;
  sys_object_id: string;
  os: string;
  os_version: string;
  device_type: string;
  location: string;
  status: string;
  uptime_sec: number;
  last_polled_at: string;
  notes: string;
  disabled: boolean;
  ignored: boolean;
  asset_id: string;
  asset_code: string;
  asset_name: string;
  asset_match: string;
  ipam_notes: string;
  asset_override: boolean;
  synced_at: string;
  ports_down: number;
  ports_total: number;
  active_alerts: number;
}

export interface NmsInterface {
  id: number;
  device_id: number;
  if_index: number;
  name: string;
  description: string;
  interface_type: string;
  is_physical: boolean;
  admin_status: string;
  oper_status: string;
  speed_bps: number;
  mac: string;
  vlan: string;
  in_bps?: number | null;
  out_bps?: number | null;
  in_perc?: number | null;
  out_perc?: number | null;
  in_errors_delta?: number | null;
  out_errors_delta?: number | null;
  last_polled_at?: string;
}

export interface NmsAlert {
  id: number;
  device_id: number;
  rule_id: number;
  rule_name: string;
  severity: string;
  state: number;
  message: string;
  timestamp: string;
  notes: string;
  detail_json?: Record<string, unknown>;
  active: boolean;
  ack_note: string;
  ack_by: string;
  ack_at: string;
  device_name: string;
  device_ip: string;
}

export interface NmsLink {
  id: number;
  local_device_id: number;
  local_port_id: number;
  remote_device_id: number;
  remote_hostname: string;
  remote_port: string;
  protocol: string;
  active: boolean;
  local_device_name: string;
  remote_device_name: string;
  local_port_name: string;
  local_device_status: string;
}

export interface NmsDownPort {
  id: number;
  device_id: number;
  name: string;
  oper_status: string;
  speed_bps: number;
  device_name: string;
  device_ip: string;
  last_polled_at: string;
}

export interface NmsOverview {
  settings: NmsSettings;
  devices: { total: number; up: number; down: number; linked_assets: number };
  interfaces: { physical_total: number; physical_up: number; physical_down: number };
  links: { active: number };
  alerts: { active: number; acknowledged: number };
  access?: NmsAccessSummary;
  recent_devices: NmsDevice[];
  recent_alerts: NmsAlert[];
  down_ports: NmsDownPort[];
  synced_at: string;
}

export interface NmsAccessSummary {
  fdb_entries: number;
  mac_addresses: number;
  active_ports: number;
  known_macs: number;
  total_client_macs: number;
  owner_matched_macs?: number;
  coverage_percent: number;
  fdb_synced_at: string;
}

export interface NmsAccessPort {
  id: number;
  device_id: number;
  device_name: string;
  device_ip: string;
  device_asset_code: string;
  device_asset_name: string;
  name: string;
  description: string;
  oper_status: string;
  speed_bps: number;
  vlan: number;
  is_physical: boolean;
  mac_count: number;
  fdb_updated_at: string;
}

export interface NmsAccessHit {
  fdb_id: number;
  mac: string;
  mac_formatted: string;
  client_id: string;
  hostname: string;
  ip_addresses: string[];
  owner: string;
  owner_department: string;
  owner_email: string;
  owner_code: string;
  client_asset_code: string;
  owner_match: string;
  owner_confidence: number;
  owner_evidence: string[];
  confidence: number;
  confidence_label: string;
  primary: boolean;
  evidence: string[];
  last_seen: string;
  port: NmsAccessPort;
}

export interface NmsAccessResponse {
  query: string;
  summary: NmsAccessSummary;
  total: number;
  primary_total: number;
  items: NmsAccessHit[];
}

export interface NmsDeviceAccessResponse {
  device_id: number;
  total: number;
  active_ports: number;
  items: NmsAccessHit[];
}

export interface NmsSyncReport {
  ok?: boolean;
  synced_at: string;
  devices: number;
  ports: number;
  links: number;
  alerts: number;
  linked_assets: number;
  server_version: string;
  error?: string;
}

export interface NmsTestResult {
  ok: boolean;
  version: string;
  devices: number;
  ports: number;
  sensors: number;
}

export const DEVICE_TYPE_META: Record<string, { label: string; color: string }> = {
  switch: { label: '交换机', color: 'blue' },
  router: { label: '路由器', color: 'purple' },
  firewall: { label: '防火墙', color: 'red' },
  ap: { label: '无线 AP', color: 'cyan' },
  server: { label: '服务器', color: 'geekblue' },
  other: { label: '其他', color: 'default' },
};

export const DEVICE_TYPE_OPTIONS = Object.entries(DEVICE_TYPE_META).map(([value, meta]) => ({
  value,
  label: meta.label,
}));

export function deviceTypeMeta(value?: string | null): { label: string; color: string } {
  return (value && DEVICE_TYPE_META[value]) || DEVICE_TYPE_META.other;
}

export const DEVICE_STATUS_META: Record<string, { label: string; color: string }> = {
  up: { label: '在线', color: 'green' },
  down: { label: '离线', color: 'red' },
  unknown: { label: '未知', color: 'default' },
};

export function deviceStatusMeta(value?: string | null): { label: string; color: string } {
  return (value && DEVICE_STATUS_META[value]) || DEVICE_STATUS_META.unknown;
}

export const DEVICE_STATUS_OPTIONS = [
  { value: 'all', label: '全部状态' },
  { value: 'up', label: '在线' },
  { value: 'down', label: '离线' },
];

export const SEVERITY_META: Record<string, { label: string; color: string }> = {
  critical: { label: '严重', color: 'red' },
  warning: { label: '警告', color: 'orange' },
  info: { label: '提示', color: 'blue' },
  ok: { label: '正常', color: 'green' },
};

export function severityMeta(value?: string | null): { label: string; color: string } {
  return (
    (value && SEVERITY_META[value.toLowerCase()]) || {
      label: value || '未分级',
      color: 'default',
    }
  );
}

export const ALERT_STATUS_OPTIONS = [
  { value: 'active', label: '活动告警' },
  { value: 'acknowledged', label: '已确认' },
  { value: 'resolved', label: '已恢复' },
  { value: 'all', label: '全部' },
];

export const ALERT_SEVERITY_OPTIONS = [
  { value: 'all', label: '全部级别' },
  { value: 'critical', label: '严重' },
  { value: 'warning', label: '警告' },
];

export const OPER_STATUS_META: Record<string, { label: string; color: string }> = {
  up: { label: 'Up', color: 'green' },
  down: { label: 'Down', color: 'red' },
  unknown: { label: '未知', color: 'default' },
};

export function operStatusMeta(value?: string | null): { label: string; color: string } {
  return (value && OPER_STATUS_META[value]) || OPER_STATUS_META.unknown;
}

export function adminStatusLabel(value?: string | null): string {
  return value === 'up' ? '管理 Up' : value === 'down' ? '管理 Down' : '管理未知';
}

export function formatBps(value: unknown): string {
  const number = Number(value);
  if (!Number.isFinite(number) || number <= 0) return '0 bps';
  const units = ['bps', 'Kbps', 'Mbps', 'Gbps', 'Tbps'];
  let index = 0;
  let scaled = number;
  while (scaled >= 1000 && index < units.length - 1) {
    scaled /= 1000;
    index += 1;
  }
  return `${scaled >= 100 ? scaled.toFixed(0) : scaled.toFixed(1)} ${units[index]}`;
}

export function formatSpeed(bps: unknown): string {
  const number = Number(bps);
  if (!Number.isFinite(number) || number <= 0) return '—';
  return formatBps(number);
}

export function formatUptime(value: unknown): string {
  const number = Number(value);
  if (!Number.isFinite(number) || number <= 0) return '—';
  const days = Math.floor(number / 86400);
  const hours = Math.floor((number % 86400) / 3600);
  const minutes = Math.floor((number % 3600) / 60);
  if (days > 0) return `${days} 天 ${hours} 小时`;
  if (hours > 0) return `${hours} 小时 ${minutes} 分`;
  return `${minutes} 分钟`;
}

export function assetMatchLabel(value?: string | null): string {
  switch (value) {
    case 'serial': return '序列号匹配';
    case 'ip': return '管理地址匹配';
    case 'system_name': return '系统名匹配';
    case 'manual': return '人工关联';
    default: return '自动匹配';
  }
}

export function syncStatusMeta(status?: string | null): { label: string; color: string } {
  if (status === 'ok') return { label: '同步正常', color: 'green' };
  if (status === 'error') return { label: '同步失败', color: 'red' };
  return { label: '尚未同步', color: 'default' };
}

export function alertSummary(alert: NmsAlert): string {
  return alert.message || alert.rule_name || 'LibreNMS 告警';
}

export function confidenceMeta(value?: number | null): { label: string; color: string } {
  if (value == null) return { label: '未知', color: 'default' };
  if (value >= 90) return { label: '高', color: 'green' };
  if (value >= 70) return { label: '中', color: 'blue' };
  return { label: '低', color: 'orange' };
}

export function evidenceMeta(label: string): { color: string } {
  if (label.includes('终端')) return { color: 'green' };
  if (label.includes('资产使用人')) return { color: 'purple' };
  if (label.includes('IPAM')) return { color: 'cyan' };
  if (label.includes('冲突')) return { color: 'red' };
  return { color: 'blue' };
}

export interface NmsUnifiedAlert {
  uid: string;
  source: 'network' | 'client';
  source_id: number | string;
  target: string;
  detail: string;
  rule: string;
  severity: string;
  status: 'pending' | 'acknowledged';
  timestamp: string;
  message: string;
  ack_by?: string | null;
  ack_note?: string | null;
  device_id?: number;
  client_id?: string;
  kind?: string;
  ack_endpoint: string;
}

export interface NmsDownPort {
  id: number;
  device_id: number;
  name: string;
  description: string;
  admin_status: string;
  oper_status: string;
  speed_bps: number;
  device_name: string;
  device_ip: string;
  category: 'link_down' | 'recently_active' | 'idle';
}

export interface NmsUnlinkedDevice {
  id: number;
  name: string;
  mgmt_ip: string;
  serial: string;
  vendor: string;
  model: string;
  system_name: string;
  status: string;
  ipam_notes: string;
  last_polled_at: string;
  serial_missing: boolean;
  suspect_non_network: boolean;
  asset_candidate?: string | null;
}

export function ownerMatchMeta(value?: string | null): { label: string; color: string } {
  switch (value) {
    case '人工确认': return { label: '人工确认', color: 'green' };
    case '自动建议': return { label: '自动建议', color: 'blue' };
    case 'IPAM 登记': return { label: 'IPAM 登记', color: 'cyan' };
    case '历史关联': return { label: '历史关联', color: 'orange' };
    case '多使用人候选': return { label: '多使用人候选', color: 'orange' };
    default: return { label: '未匹配', color: 'default' };
  }
}
