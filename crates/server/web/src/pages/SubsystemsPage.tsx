import { useCallback, useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { Alert, Button, Card, Skeleton, Space, Tag, Typography } from 'antd';
import {
  ApartmentOutlined,
  ClusterOutlined,
  DatabaseOutlined,
  DesktopOutlined,
  ReloadOutlined,
} from '@ant-design/icons';
import PageHeader from '../components/PageHeader';
import { errorText, isAbortError } from '../lib/api';
import { humanTime } from '../lib/format';
import { usePolling } from '../hooks/usePolling';

const ICONS: Record<string, ReactNode> = {
  desktop_ops: <DesktopOutlined />,
  assets: <DatabaseOutlined />,
  ipam: <ClusterOutlined />,
  nms: <ApartmentOutlined />,
};

const STATUS_COLORS: Record<string, string> = {
  active: 'green',
  unconfigured: 'orange',
  planned: 'default',
};

function metricValue(value: unknown): string {
  return typeof value === 'number' ? value.toLocaleString('zh-CN') : String(value ?? '—');
}

/** 四大子系统总览：桌面运维、资产系统、IP 管理系统、网络管理系统（待开发）。 */
export default function SubsystemsPage({ api, onNavigate }: any) {
  const [items, setItems] = useState<any[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  const load = useCallback(async (signal?: AbortSignal) => {
    try {
      const data = await api('/api/admin/subsystems', signal ? { signal } : undefined);
      setItems(Array.isArray(data?.items) ? data.items : []);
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
  }, [load]);
  usePolling(() => load(), { intervalMs: 60_000 });

  const header = (
    <PageHeader
      overline="UNIFIED SUBSYSTEMS"
      title="子系统总览"
      description="Furnace 统一平台承载桌面运维、资产、IP 管理与网络管理四大子系统，共用服务端、数据库与管理端鉴权。"
      extra={<Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>刷新</Button>}
    />
  );

  if (loading && !items.length && !error) {
    return (
      <>
        {header}
        <Card className="inner-card"><Skeleton active paragraph={{ rows: 6 }} /></Card>
      </>
    );
  }

  return (
    <>
      {header}
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取子系统状态"
          description={error}
          action={<Button size="small" onClick={() => void load()}>重试</Button>}
        />
      )}
      <div className="subsystem-grid">
        {items.map((item: any) => {
          const pending = Boolean(item.pending);
          const page = String(item.entry || '').replace(/^#\//, '');
          const sync = item.last_sync;
          return (
            <Card
              key={item.key}
              className="inner-card subsystem-card"
              title={
                <div className="subsystem-heading">
                  <span className={`subsystem-icon subsystem-icon--${item.key}`} aria-hidden="true">{ICONS[item.key]}</span>
                  <Typography.Text strong>{item.name}</Typography.Text>
                  <Tag color={STATUS_COLORS[item.status] || 'default'}>{item.status_label || item.status}</Tag>
                </div>
              }
            >
              <Typography.Paragraph type="secondary" style={{ margin: 0 }}>{item.description}</Typography.Paragraph>
              {Array.isArray(item.metrics) && item.metrics.length > 0 && (
                <div className="subsystem-metrics">
                  {item.metrics.map((metric: any) => (
                    <div className="subsystem-metric" key={metric.label}>
                      <b>{metricValue(metric.value)}</b>
                      <span>{metric.label}</span>
                    </div>
                  ))}
                </div>
              )}
              {item.key === 'assets' && sync?.at && (
                <Typography.Paragraph type="secondary" style={{ margin: '6px 0 0' }}>
                  最近同步：{sync.status === 'success' ? '成功' : sync.status === 'running' ? '进行中' : '失败'} · {humanTime(sync.at)}
                </Typography.Paragraph>
              )}
              {Array.isArray(item.capabilities) && item.capabilities.length > 0 && (
                <Space wrap size={[4, 4]} style={{ marginTop: 8 }}>
                  {item.capabilities.map((capability: string) => <Tag key={capability}>{capability}</Tag>)}
                </Space>
              )}
              <div className="subsystem-actions">
                {pending || !page
                  ? <Button disabled>{pending ? '待开发' : '暂无入口'}</Button>
                  : <Button type="primary" onClick={() => onNavigate?.(page)}>进入系统</Button>}
              </div>
            </Card>
          );
        })}
      </div>
    </>
  );
}
