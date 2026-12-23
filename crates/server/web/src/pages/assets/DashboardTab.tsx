import { useCallback, useEffect, useState } from 'react';
import { Alert, Card, Skeleton } from 'antd';
import { CheckCircleOutlined, DatabaseOutlined, InboxOutlined, TeamOutlined } from '@ant-design/icons';
import Stat from '../../components/Stat';
import { errorText, isAbortError } from '../../lib/api';
import { usePolling } from '../../hooks/usePolling';
import RankBars from './RankBars';
import type { AssetDashboard, AssetStats } from './types';

const EMPTY: AssetDashboard = {
  total: 0,
  used: 0,
  normal: 0,
  unassigned: 0,
  categories: [],
  brands: [],
  asset_statuses: [],
  device_statuses: [],
  departments: [],
  locations: [],
  purchase_years: [],
};

const CHARTS: Array<{ key: keyof AssetDashboard; title: string }> = [
  { key: 'categories', title: '资产分类分布' },
  { key: 'asset_statuses', title: '资产状态分布' },
  { key: 'brands', title: '品牌 Top10' },
  { key: 'purchase_years', title: '购置年份分布' },
  { key: 'locations', title: '所在位置 Top12' },
  { key: 'device_statuses', title: '设备状态分布' },
];

function fmtCount(value: unknown): string {
  return typeof value === 'number' && Number.isFinite(value) ? value.toLocaleString('zh-CN') : '—';
}

/** 资产大屏：核心指标 + 六项分布排行，60 秒自动刷新。 */
export default function DashboardTab({ api, version = 0 }: { api: any; version?: number }) {
  const [dashboard, setDashboard] = useState<AssetDashboard | null>(null);
  const [stats, setStats] = useState<AssetStats | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  const load = useCallback(async (signal?: AbortSignal) => {
    try {
      const options = signal ? { signal } : undefined;
      const [nextDashboard, nextStats] = await Promise.all([
        api('/api/admin/it-assets/dashboard', options),
        api('/api/admin/it-assets/stats', options),
      ]);
      setDashboard(nextDashboard || EMPTY);
      setStats(nextStats || null);
      setError('');
      return true;
    } catch (reason) {
      if (!isAbortError(reason)) setError(errorText(reason));
      return false;
    } finally {
      setLoading(false);
    }
  }, [api]);

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load, version]);
  usePolling(() => load(), { intervalMs: 60_000 });

  if (loading && !dashboard) return <Card className="inner-card"><Skeleton active paragraph={{ rows: 8 }} /></Card>;

  const data = dashboard || EMPTY;
  return (
    <>
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取资产看板"
          description={error}
          action={<span className="asset-inline-action"><a onClick={() => void load()}>重试</a></span>}
        />
      )}
      {stats?.configured === false && (
        <Alert
          style={{ marginBottom: 8 }}
          type="warning"
          showIcon
          title="尚未配置易盘点凭据"
          description="当前仅展示本地已有台账数据；请在服务端配置 epandian_app_id / epandian_app_secret 后到「同步设置」执行同步。"
        />
      )}
      <div className="stat-grid">
        <Stat label="IT 资产总数" value={fmtCount(data?.total)} icon={<DatabaseOutlined />} description="易盘点台账当前记录" tone="blue" />
        <Stat label="已领用 · 有使用人" value={fmtCount(data?.used)} icon={<TeamOutlined />} description="已分配至员工或部门" tone="green" />
        <Stat label="设备正常" value={fmtCount(data?.normal)} icon={<CheckCircleOutlined />} description="设备状态为正常" tone="blue" />
        <Stat label="待分配" value={fmtCount(data?.unassigned)} icon={<InboxOutlined />} description="尚无使用人的资产" tone="orange" />
      </div>
      <div className="asset-chart-grid">
        {CHARTS.map((chart) => (
          <Card key={chart.key} className="inner-card chart-card" size="small" title={chart.title}>
            <RankBars data={data[chart.key] as any} />
          </Card>
        ))}
      </div>
    </>
  );
}
