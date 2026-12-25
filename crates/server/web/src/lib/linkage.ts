// 三系统联动（设备 / 资产 / IP）展示用的枚举与文案，供设备详情、资产查询与 IP 台账共用。
import { humanTime } from './format';

export const LINK_STATE_META: Record<string, { label: string; color: string }> = {
  suggested: { label: '建议', color: 'orange' },
  confirmed: { label: '已确认', color: 'green' },
  stale: { label: '待核对', color: 'default' },
  conflict: { label: '冲突', color: 'red' },
  released: { label: '已解除', color: 'default' },
  active: { label: '活跃', color: 'green' },
};

export const LINK_SOURCE_LABEL: Record<string, string> = {
  auto: '自动匹配',
  manual: '人工确认',
  agent: '设备上报',
  arp: 'ARP/邻居探测',
};

export const LINK_ANOMALY_LABEL: Record<string, string> = {
  asset_missing_online: '资产缺失但设备近期在线',
  serial_mismatch: '硬件序列号与资产序列号不一致',
  asset_user_mismatch: '资产使用人与设备登记使用人不一致',
  ip_conflict: '同一 IP 被多台设备同时观测',
  shared_mac: '同一物理网卡被多台设备同时观测',
};

export const LINK_ANOMALY_STATUS_META: Record<string, { label: string; color: string }> = {
  open: { label: '待处理', color: 'orange' },
  resolved: { label: '已恢复', color: 'green' },
  ignored: { label: '已忽略', color: 'default' },
};

/** 资产是否已被其他设备人工确认占用；与后端 /linkage/device-asset 的 409 冲突判定同口径。 */
export function assetOccupiedBy(linkage: any, clientId: string): string {
  if (!linkage || !linkage.client_id || linkage.client_id === clientId) return '';
  if (linkage.state === 'confirmed' && linkage.source === 'manual') {
    return linkage.device_name || linkage.client_id;
  }
  return '';
}

/** 异常主体（设备 / 资产 / 地址）的深链地址。 */
export function anomalySubjectHref(anomaly: any): string {
  const id = encodeURIComponent(String(anomaly?.subject_id || ''));
  if (anomaly?.subject_type === 'device') return `#/devices/${id}?tab=linkage`;
  if (anomaly?.subject_type === 'asset') return `#/assets?tab=query&asset_id=${id}`;
  if (anomaly?.subject_type === 'address') return `#/ipam?tab=addresses&search=${id}`;
  return '#/linkage';
}

export function linkStateMeta(state?: string | null): { label: string; color: string } {
  return LINK_STATE_META[state || ''] || { label: state || '未知', color: 'default' };
}

/** 将联动异常的 detail 转为一行可读说明。 */
export function linkAnomalyText(anomaly: any): string {
  const detail = anomaly?.detail || {};
  if (anomaly?.kind === 'serial_mismatch') {
    return `关联序列号 ${detail.linked_serial || '—'}，设备当前 ${detail.device_serial || '—'}，资产 ${detail.asset_serial || '—'}`;
  }
  if (anomaly?.kind === 'asset_user_mismatch') {
    return `资产使用人 ${detail.asset_user || '—'}，设备登记 ${detail.device_user || '—'}`;
  }
  if (anomaly?.kind === 'asset_missing_online') {
    return `设备 ${detail.device_name || detail.client_id || '—'} 最近上报 ${humanTime(detail.last_seen)}`;
  }
  if (anomaly?.kind === 'ip_conflict') {
    const names = Array.isArray(detail.client_names) && detail.client_names.length ? detail.client_names : detail.clients || [];
    return `设备：${names.join('、') || '—'}`;
  }
  if (anomaly?.kind === 'shared_mac') {
    const names = Array.isArray(detail.client_names) && detail.client_names.length ? detail.client_names : detail.clients || [];
    return `物理地址 ${detail.mac || anomaly?.subject_id || '—'}，设备：${names.join('、') || '—'}${detail.window_hours ? `（${detail.window_hours} 小时内同时出现）` : ''}`;
  }
  return '';
}
