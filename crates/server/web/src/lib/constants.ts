// 后端返回的状态与动作多为英文枚举，界面统一翻译，避免中文界面里夹杂英文。
export const TASK_KINDS: Record<string, string> = {
  collect: '立即采集', network_test: '网络检测', diagnostics: '诊断信息',
  service_status: '服务状态', update: '检查更新', restart: '重启服务',
};
export const TASK_STATUS: Record<string, string> = {
  queued: '待执行', issued: '已下发', running: '执行中', done: '已完成', failed: '失败',
};
export const AUDIT_ACTIONS: Record<string, string> = {
  group_create: '新建分组', group_delete: '删除分组', group_add_device: '分组加入设备', group_remove_device: '分组移除设备',
  tag_create: '新建标签', tag_delete: '删除标签', tag_add_device: '设备添加标签', tag_remove_device: '设备移除标签',
  task_create: '创建任务', alert_ack: '确认告警', retention_save: '保存保留策略',
  software_baseline_create: '新建软件基线', software_baseline_delete: '删除软件基线',
};
export const ALERT_HINTS: Record<string, string> = {
  offline: '超过离线阈值未上报', disk_low: '磁盘可用空间低于阈值', ping_failed: '连续 Ping 失败达到阈值',
};
const EVENT_NAMES: Record<string, string> = {
  online: '恢复在线', offline: '设备离线', disk_low: '磁盘空间不足',
  alert_offline: '离线告警', alert_offline_cleared: '离线告警恢复',
  alert_ping_server: '服务器连通异常', alert_ping_server_cleared: '服务器连通恢复',
  alert_ping_gateway: '网关连通异常', alert_ping_gateway_cleared: '网关连通恢复',
  alert_ping_internet: '互联网连通异常', alert_ping_internet_cleared: '互联网连通恢复',
};

export function auditLabel(value: string): string {
  return AUDIT_ACTIONS[value] || String(value || '操作').replaceAll('_', ' ');
}
export function taskKindLabel(value: string): string {
  return TASK_KINDS[value] || String(value || '任务').replaceAll('_', ' ');
}
export function taskStatusLabel(value: string): string {
  return TASK_STATUS[value] || String(value || '—');
}
export function eventName(value: string): string {
  return EVENT_NAMES[value] || String(value || '事件').replaceAll('_', ' ');
}
// 统一的事件/告警语义色：恢复=绿、告警=红、磁盘/离线=橙、常规=蓝。
export function statusTone(value: unknown): string {
  const key = String(value || '');
  if (/(cleared|^online$|^done$|^健康$)/.test(key) || key === 'true' || key === '成功') return 'green';
  if (/(alert|^offline$|^failed$|^失败$)/.test(key) || key === 'false') return 'red';
  if (/(disk|^警告$)/.test(key)) return 'orange';
  return 'blue';
}

export const DETAIL_TABS: [string, string][] = [
  ['overview', '概况'], ['linkage', '资产与地址'], ['telemetry', '实时状态'], ['hardware', '硬件配置'], ['serials', '序列号'], ['parts', '部件更换'],
  ['network', '网络统计'], ['software', '软件清单'], ['events', '事件'], ['history', '快照历史'],
];

export const PAGE_SIZE_OPTIONS = [10, 20, 50, 100];
export const ONLINE_MS = 120_000;
export const THEME_KEY = 'furnace-ui.theme';
export const FAVORITES_KEY = 'furnace-ui.favorites';
export const SESSION_KEY = 'furnace-server.credentials';

export function tablePagination(pageSize = 20, resetKey?: string) {
  return { pageSize, showTotal: true, showSizeChanger: true, pageSizeOpts: PAGE_SIZE_OPTIONS, showQuickJumper: false, resetKey };
}
