// 纯展示格式化函数，与 React 无关，便于单测复用。
const timeFormatter = new Intl.DateTimeFormat('zh-CN', { dateStyle: 'medium', timeStyle: 'short' });
const chartTimeFormatter = new Intl.DateTimeFormat('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' });

export function humanTime(value?: string | number | null): string {
  if (!value) return '—';
  const date = new Date(value);
  return Number.isNaN(date.valueOf()) ? String(value) : timeFormatter.format(date);
}

/** 相对时间只用于近期记录；未来时间及较旧记录保留完整日期。 */
export function relativeTime(value?: string | number | null, now = Date.now()): string {
  if (value == null || value === '') return '—';
  const time = new Date(value).getTime();
  if (!Number.isFinite(time)) return String(value);
  const seconds = Math.floor((now - time) / 1000);
  if (seconds < -60 || seconds >= 7 * 86400) return humanTime(value);
  if (seconds < 60) return '刚刚';
  if (seconds < 3600) return `${Math.floor(seconds / 60)} 分钟前`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)} 小时前`;
  return `${Math.floor(seconds / 86400)} 天前`;
}

export function chartTime(value?: string | number | null): string {
  if (!value) return '';
  const date = new Date(value);
  return Number.isNaN(date.valueOf()) ? '' : chartTimeFormatter.format(date);
}

export function formatPercent(value: unknown): string {
  return value == null || !Number.isFinite(Number(value)) ? '—' : `${Number(value).toFixed(1)}%`;
}

export function formatBytes(value: unknown): string {
  if (value == null || !Number.isFinite(Number(value)) || Number(value) < 0) return '—';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let amount = Number(value);
  let unitIndex = 0;
  while (amount >= 1024 && unitIndex < units.length - 1) {
    amount /= 1024;
    unitIndex += 1;
  }
  return `${amount.toFixed(unitIndex ? 1 : 0)} ${units[unitIndex]}`;
}

export function readableFieldPath(value = ''): string {
  const labels: Record<string, string> = {
    hardware: '硬件', serials: '序列号', computer: '整机', motherboard: '主板', bios: 'BIOS', cpu: '处理器',
    memory: '内存', modules: '内存条', disks: '磁盘', partitions: '分区', gpus: '显卡', displays: '显示器',
    network: '网卡', audio: '音频设备', name: '名称', manufacturer: '厂商', model: '型号', serial: '序列号',
    capacity_bytes: '容量', size_bytes: '容量', bus: '总线', media: '介质类型', health: '健康状态',
    driver_version: '驱动版本', native_width: '原生宽度', native_height: '原生高度', width: '宽度', height: '高度',
    refresh_hz: '刷新率', mac_address: 'MAC 地址', ip_addresses: 'IP 地址', ssid: 'Wi-Fi 名称',
    signal_percent: '信号强度', channel: '信道', frequency_mhz: '频率', rx_mbps: '接收速率', tx_mbps: '发送速率',
    system_uuid: '系统 UUID',
  };
  return String(value)
    .replace(/\[(\d+)\]/g, '.$1')
    .split('.')
    .map((part) => labels[part] || (/^\d+$/.test(part) ? `第 ${Number(part) + 1} 项` : part))
    .join(' / ');
}

export function displayJson(value: unknown): string {
  if (value == null || value === '') return '—';
  if (Array.isArray(value)) return value.map(displayJson).join('、');
  if (typeof value === 'object') {
    return Object.entries(value as Record<string, unknown>)
      .map(([key, item]) => `${readableFieldPath(key)}：${displayJson(item)}`)
      .join('；');
  }
  return String(value);
}

export interface ChartPoint {
  time?: string;
  value: number | null;
}

export function thinPoints<T extends { time?: string; value?: unknown }>(points: T[], limit = 280): T[] {
  if (points.length <= limit) return points;
  const stride = Math.ceil(points.length / limit);
  const reduced = points.filter((_, index) => index % stride === 0);
  if (reduced.at(-1) !== points.at(-1)) reduced.push(points.at(-1) as T);
  return reduced;
}
