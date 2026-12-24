// 网络管理（NMS）前后端共用的响应结构、展示枚举与格式化工具。
import { formatPercent, humanTime } from './format';

export interface NmsSettings {
  poll_interval_sec: number;
  offline_failures: number;
  utilization_threshold: number;
  utilization_sustain_sec: number;
  error_rate_threshold: number;
}

export const DEFAULT_SETTINGS: NmsSettings = {
  poll_interval_sec: 300,
  offline_failures: 3,
  utilization_threshold: 80,
  utilization_sustain_sec: 300,
  error_rate_threshold: 1,
};

export interface NmsOverview {
  devices: { total: number; enabled: number; up: number; down: number; unknown: number };
  interfaces: { physical_total: number; physical_up: number; physical_down: number };
  alerts: { active: number; critical: number; warning: number; acknowledged: number };
  last_poll_at: string | null;
  top_interfaces: NmsTopInterface[];
  recent_devices: NmsDeviceSummary[];
  recent_alerts: NmsAlert[];
  settings: NmsSettings;
}

export interface NmsTopInterface {
  device_id: number;
  device_name: string;
  if_index: number;
  if_name: string;
  speed_bps: number;
  in_bps: number;
  out_bps: number;
  utilization_percent: number;
}

export interface NmsDeviceSummary {
  id: number;
  name: string;
  mgmt_ip: string;
  device_type: string;
  vendor: string;
  model: string;
  status: string;
  location: string;
  last_poll_at: string | null;
  last_success_at: string | null;
  last_error: string;
  active_alerts: number;
}

export interface NmsDevice {
  id: number;
  name: string;
  mgmt_ip: string;
  device_type: string;
  vendor: string;
  model: string;
  serial: string;
  os_version: string;
  sys_object_id: string;
  sys_descr: string;
  sys_location: string;
  sys_contact: string;
  location: string;
  rack: string;
  credential_id: number | null;
  credential_name: string;
  poll_interval_sec: number;
  effective_poll_interval_sec: number;
  enabled: boolean;
  status: string;
  last_poll_at: string | null;
  last_success_at: string | null;
  last_error: string;
  uptime_seconds: number | null;
  consecutive_failures: number;
  notes: string;
  created_at: string;
  updated_at: string;
  physical_interfaces: number;
  interfaces_up: number;
  interfaces_down: number;
  interfaces_total: number;
  active_alerts: number;
}

export interface NmsCredential {
  id: number;
  name: string;
  kind: string;
  username: string;
  auth_protocol: string;
  priv_protocol: string;
  secret_configured: boolean;
  secret_masked: string;
  device_count: number;
  created_at: string;
  updated_at: string;
}

export interface NmsInterface {
  if_index: number;
  if_name: string;
  if_descr: string;
  if_alias: string;
  if_type: number;
  admin_status: number;
  oper_status: number;
  speed_bps: number;
  mac_address: string;
  mtu: number;
  is_physical: boolean;
  last_change_at: string | null;
  in_bps: number;
  out_bps: number;
  utilization_percent: number;
  in_errors_delta: number;
  out_errors_delta: number;
  high_util_since: string | null;
  updated_at: string;
  last_poll_at: string | null;
}

export interface NmsAlert {
  id: number;
  device_id: number;
  device_name: string;
  device_ip: string;
  kind: string;
  subject: string;
  severity: string;
  active: boolean;
  detail: Record<string, any>;
  first_seen_at: string;
  last_seen_at: string;
  resolved_at: string | null;
  ack_by: string | null;
  ack_at: string | null;
  ack_note: string;
}

export interface NmsProbeResult {
  ok: boolean;
  latency_ms?: number;
  error?: string;
  system?: {
    descr?: string;
    object_id?: string;
    name?: string;
    uptime_seconds?: number;
    contact?: string;
    location?: string;
  };
  identification?: { vendor?: string; model?: string; device_type?: string };
}

export interface NmsPollReport {
  ok: boolean;
  status: string;
  error: string | null;
  warning: string | null;
  latency_ms: number | null;
  interfaces: number | null;
  interfaces_up: number | null;
  active_alerts: number;
}

export interface NmsMetricSeries {
  at: string;
  in_bps: number;
  out_bps: number;
  in_errors: number;
  out_errors: number;
  samples: number;
}

export interface NmsDeviceSample {
  at: string;
  cpu_percent: number | null;
  mem_percent: number | null;
  temperature_c: number | null;
  uptime_seconds: number | null;
}

export interface NmsMetricsResponse {
  range: string;
  if_index: number | null;
  bucket_seconds: number;
  since: string;
  interface_series: NmsMetricSeries[];
  device_series: NmsDeviceSample[];
}

export const DEVICE_TYPE_META: Record<string, { label: string; color: string }> = {
  switch: { label: '交换机', color: 'blue' },
  router: { label: '路由器', color: 'geekblue' },
  firewall: { label: '防火墙', color: 'volcano' },
  ap: { label: '无线 AP', color: 'cyan' },
  server: { label: '服务器', color: 'purple' },
  other: { label: '其他', color: 'default' },
};

export const DEVICE_TYPE_OPTIONS = Object.entries(DEVICE_TYPE_META).map(([value, meta]) => ({ value, label: meta.label }));

export function deviceTypeMeta(value?: string | null): { label: string; color: string } {
  return DEVICE_TYPE_META[String(value || '')] || { label: value ? String(value) : '未知', color: 'default' };
}

export const DEVICE_STATUS_META: Record<string, { label: string; color: string }> = {
  up: { label: '在线', color: 'green' },
  down: { label: '离线', color: 'red' },
  unknown: { label: '未知', color: 'default' },
};

export function deviceStatusMeta(value?: string | null): { label: string; color: string } {
  return DEVICE_STATUS_META[String(value || '')] || { label: value ? String(value) : '未知', color: 'default' };
}

export const DEVICE_STATUS_OPTIONS = [
  { value: 'all', label: '全部状态' },
  { value: 'up', label: '在线' },
  { value: 'down', label: '离线' },
  { value: 'unknown', label: '未知' },
];

export const ALERT_KIND_META: Record<string, { label: string; color: string }> = {
  device_offline: { label: '设备失联', color: 'red' },
  port_down: { label: '端口 Down', color: 'orange' },
  utilization_high: { label: '利用率过高', color: 'gold' },
  errors_high: { label: '错包率过高', color: 'orange' },
};

export function alertKindMeta(value?: string | null): { label: string; color: string } {
  return ALERT_KIND_META[String(value || '')] || { label: value ? String(value) : '未知类型', color: 'default' };
}

export const SEVERITY_META: Record<string, { label: string; color: string }> = {
  critical: { label: '严重', color: 'red' },
  warning: { label: '警告', color: 'orange' },
};

export function severityMeta(value?: string | null): { label: string; color: string } {
  return SEVERITY_META[String(value || '')] || { label: value ? String(value) : '—', color: 'default' };
}

export const ALERT_STATUS_OPTIONS = [
  { value: 'active', label: '活动' },
  { value: 'resolved', label: '已恢复' },
  { value: 'all', label: '全部' },
];

export const ALERT_SEVERITY_OPTIONS = [
  { value: 'all', label: '全部级别' },
  { value: 'critical', label: '严重' },
  { value: 'warning', label: '警告' },
];

export function alertStatusMeta(alert: NmsAlert): { label: string; color: string } {
  if (!alert?.active) return { label: '已恢复', color: 'default' };
  if (alert.ack_at) return { label: '已确认', color: 'blue' };
  return { label: '活动', color: alert.severity === 'critical' ? 'red' : 'orange' };
}

export const OPER_STATUS_META: Record<number, { label: string; color: string }> = {
  1: { label: 'Up', color: 'green' },
  2: { label: 'Down', color: 'red' },
  3: { label: 'Testing', color: 'blue' },
  4: { label: 'Unknown', color: 'default' },
  5: { label: 'Dormant', color: 'default' },
  6: { label: 'Not Present', color: 'default' },
  7: { label: 'Lower Layer Down', color: 'orange' },
};

export function operStatusMeta(value: unknown): { label: string; color: string } {
  const code = Number(value);
  return OPER_STATUS_META[code] || { label: Number.isFinite(code) ? `状态 ${code}` : '未知', color: 'default' };
}

export function adminStatusLabel(value: unknown): string {
  const code = Number(value);
  if (code === 1) return 'Up';
  if (code === 2) return 'Down';
  if (code === 3) return 'Testing';
  return Number.isFinite(code) ? `状态 ${code}` : '—';
}

/** 比特率（bps）按 1000 进制换算，与设备端口速率口径一致。 */
export function formatBps(value: unknown): string {
  if (value == null || value === '') return '—';
  const number = Number(value);
  if (!Number.isFinite(number)) return '—';
  if (number <= 0) return '0 bps';
  const units = ['bps', 'Kbps', 'Mbps', 'Gbps', 'Tbps'];
  let amount = number;
  let index = 0;
  while (amount >= 1000 && index < units.length - 1) {
    amount /= 1000;
    index += 1;
  }
  const digits = amount >= 100 ? 0 : amount >= 10 ? 1 : 2;
  return `${amount.toFixed(digits)} ${units[index]}`;
}

/** 把 bps 换算为 Mbps 数值，供趋势图使用。 */
export function toMbps(value: unknown): number {
  const number = Number(value);
  return Number.isFinite(number) ? Math.round(number / 10_000) / 100 : 0;
}

export function formatUptime(value: unknown): string {
  if (value == null || value === '') return '—';
  const seconds = Number(value);
  if (!Number.isFinite(seconds) || seconds < 0) return '—';
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  if (days > 0) return `${days} 天 ${hours} 小时`;
  if (hours > 0) return `${hours} 小时 ${minutes} 分钟`;
  if (minutes > 0) return `${minutes} 分钟`;
  return `${Math.floor(seconds)} 秒`;
}

export function probeSummary(result?: NmsProbeResult | null): string {
  if (!result) return '';
  if (!result.ok) return result.error || '探测失败';
  const parts: string[] = [];
  if (result.latency_ms != null) parts.push(`延迟 ${result.latency_ms} ms`);
  const identification = result.identification;
  if (identification?.vendor || identification?.model) {
    parts.push([identification.vendor, identification.model].filter(Boolean).join(' '));
  }
  if (result.system?.name) parts.push(`系统名称 ${result.system.name}`);
  if (result.system?.uptime_seconds != null) parts.push(`运行 ${formatUptime(result.system.uptime_seconds)}`);
  return parts.join(' · ') || '探测成功';
}

export function pollReportText(report?: NmsPollReport | null): string {
  if (!report) return '轮询未返回结果';
  if (!report.ok) {
    return `轮询失败：${report.error || '设备无响应'}（当前状态：${deviceStatusMeta(report.status).label}，活动告警 ${report.active_alerts ?? 0} 条）`;
  }
  const parts: string[] = [];
  if (report.latency_ms != null) parts.push(`延迟 ${report.latency_ms} ms`);
  if (report.interfaces != null) parts.push(`物理端口 ${report.interfaces_up ?? 0}/${report.interfaces} 在线`);
  if (report.warning) parts.push(report.warning);
  if (report.active_alerts > 0) parts.push(`活动告警 ${report.active_alerts} 条`);
  return `轮询成功：${parts.join('，') || '设备响应正常'}`;
}

export function alertSubjectText(alert: NmsAlert): string {
  if (alert.kind === 'device_offline') return '设备连通性';
  const name = alert.detail?.if_name;
  return name ? String(name) : `端口 #${alert.subject || '—'}`;
}

export function alertDetailSummary(alert: NmsAlert): string {
  const detail = alert.detail || {};
  switch (alert.kind) {
    case 'device_offline': {
      const failures = detail.failures ?? '—';
      const threshold = detail.offline_threshold ?? '—';
      return `连续失败 ${failures} 次（阈值 ${threshold} 次）：${detail.error || '设备无响应'}`;
    }
    case 'port_down': {
      const name = detail.if_name ? `端口 ${detail.if_name}` : `端口 #${detail.if_index ?? alert.subject}`;
      const status = operStatusMeta(detail.status).label;
      const changed = detail.last_change_at ? `，状态变化于 ${humanTime(detail.last_change_at)}` : '';
      return `${name} 从 Up 变为 ${status}${changed}`;
    }
    case 'utilization_high': {
      const name = detail.if_name ? `端口 ${detail.if_name}` : `端口 #${detail.if_index ?? alert.subject}`;
      return `${name} 利用率 ${formatPercent(detail.utilization_percent)}，超过阈值 ${detail.threshold ?? '—'}% 且持续 ≥ ${detail.sustain_seconds ?? '—'} 秒`;
    }
    case 'errors_high': {
      const name = detail.if_name ? `端口 ${detail.if_name}` : `端口 #${detail.if_index ?? alert.subject}`;
      return `${name} 错包率 ${formatPercent(detail.ratio_percent)}（阈值 ${detail.threshold ?? '—'}%），错包 ${detail.errors ?? 0} 个 / 报文 ${detail.packets ?? 0} 个`;
    }
    default: {
      try {
        return Object.keys(detail).length ? JSON.stringify(detail) : '—';
      } catch {
        return '—';
      }
    }
  }
}
