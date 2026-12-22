export interface ChartPoint {
  name: string;
  value: number;
}

export interface AssetLinkSummary {
  client_id: string;
  device_name: string;
  online: boolean;
  state: string;
  source: string;
  confidence: number;
  ip?: string | null;
}

export interface AssetRow {
  epandian_id: string;
  asset?: string;
  asset_code?: string;
  asset_name?: string;
  category?: string;
  brand?: string;
  model?: string;
  serial_no?: string;
  user_open_id?: string;
  user_name?: string;
  user_email?: string;
  user_code?: string;
  user_department?: string;
  asset_status?: string;
  device_status?: string;
  location?: string;
  purchase_date?: string;
  receive_date?: string;
  tags?: string;
  synced_at?: string;
  last_seen_run_id?: number;
  sync_presence?: string;
  /**
   * 后端联动层附带的关联信息：
   * 列表行为摘要（AssetLinkSummary），详情为 { devices, anomalies } 关系视图。
   */
  linkage?: AssetLinkSummary | { devices: any[]; anomalies: any[] } | null;
  raw?: unknown;
}

export interface AssetFilterOptions {
  categories: string[];
  brands: string[];
  asset_statuses: string[];
  device_statuses: string[];
  departments: string[];
  locations: string[];
}

export interface AssetDashboard {
  total: number;
  used: number;
  normal: number;
  unassigned: number;
  categories: ChartPoint[];
  brands: ChartPoint[];
  asset_statuses: ChartPoint[];
  device_statuses: ChartPoint[];
  departments: ChartPoint[];
  locations: ChartPoint[];
  purchase_years: ChartPoint[];
}

export interface SyncRun {
  id: number;
  started_at?: string;
  finished_at?: string;
  status?: string;
  fetched?: number;
  kept?: number;
  error?: string;
}

export interface AssetStats {
  asset_count: number;
  last_sync?: SyncRun | null;
  last_success?: { id: number; finished_at?: string } | null;
  presence?: Record<string, number>;
  schedule?: string;
  next_run_at?: string;
  configured?: boolean;
  root_category_code?: string;
  person_lookup?: boolean;
  api_base?: string;
}

export interface SyncSettings {
  frequency: 'daily' | 'weekly';
  hour: string;
  minute: string;
  weekday: string;
}

export const WEEKDAY_OPTIONS = [
  { value: 'mon', label: '周一' },
  { value: 'tue', label: '周二' },
  { value: 'wed', label: '周三' },
  { value: 'thu', label: '周四' },
  { value: 'fri', label: '周五' },
  { value: 'sat', label: '周六' },
  { value: 'sun', label: '周日' },
];
