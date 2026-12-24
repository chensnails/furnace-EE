// 轻量 hash 路由：URL 可直达页面、设备与详情标签，未知路由交给调用方兜底。
// 四大子系统：桌面运维、资产系统、IP 管理系统、网络管理系统；联动异常为跨系统处置页。
// 格式：#/devices、#/devices/<clientId>?tab=hardware、#/nms、#/nms/devices/<id>?tab=metrics、
//       #/alerts、#/linkage、#/subsystems、#/assets、#/ipam
export type PageKey = 'subsystems' | 'devices' | 'alerts' | 'operations' | 'agents' | 'identity' | 'api' | 'assets' | 'ipam' | 'nms' | 'linkage';

export const PAGE_KEYS: PageKey[] = ['subsystems', 'devices', 'alerts', 'operations', 'agents', 'identity', 'api', 'assets', 'ipam', 'nms', 'linkage'];

const PAGE_ALIASES: Record<string, PageKey> = {
  subsystems: 'subsystems',
  devices: 'devices',
  alerts: 'alerts',
  events: 'alerts',
  operations: 'operations',
  agents: 'agents',
  identity: 'identity',
  api: 'api',
  assets: 'assets',
  ipam: 'ipam',
  nms: 'nms',
  linkage: 'linkage',
};

export interface AppRoute {
  page: PageKey;
  deviceId: string;
  tab: string;
  params: Record<string, string>;
  /** 原始 hash 无法识别时的页面段（空字符串表示正常） */
  unknown: string;
}

function decodeSegment(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

export function parseRoute(hash: string): AppRoute {
  const raw = String(hash || '').replace(/^#/, '');
  const [pathPart, queryPart = ''] = raw.split('?');
  const segments = pathPart.split('/').filter(Boolean);
  const head = segments[0] || '';
  const page = PAGE_ALIASES[head] || 'devices';
  const unknown = head && !PAGE_ALIASES[head] ? decodeSegment(head) : '';
  const params: Record<string, string> = {};
  for (const [key, value] of new URLSearchParams(queryPart)) params[key] = value;
  const deviceId = page === 'devices'
    ? (segments.length > 1 ? decodeSegment(segments[1]) : (params.client_id || ''))
    : page === 'nms' && segments[1] === 'devices' && segments.length > 2
      ? decodeSegment(segments[2])
      : '';
  const tab = deviceId ? params.tab || 'overview' : '';
  return { page, deviceId, tab, params, unknown };
}

export interface RouteOptions {
  deviceId?: string;
  tab?: string;
  params?: Record<string, string | undefined | null>;
}

export function routeHref(page: PageKey, options: RouteOptions = {}): string {
  const segments: string[] = [page];
  const hasDetail = (page === 'devices' || page === 'nms') && Boolean(options.deviceId);
  if (page === 'devices' && options.deviceId) segments.push(encodeURIComponent(options.deviceId));
  if (page === 'nms' && options.deviceId) segments.push('devices', encodeURIComponent(options.deviceId));
  const query = new URLSearchParams();
  const params = options.params || {};
  if (hasDetail && options.tab && options.tab !== 'overview') query.set('tab', options.tab);
  for (const [key, value] of Object.entries(params)) {
    if (value != null && value !== '' && value !== 'all' && !(hasDetail && key === 'tab')) query.set(key, value);
  }
  const search = query.toString();
  return `#/${segments.join('/')}${search ? `?${search}` : ''}`;
}
