import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Skeleton, Space, Tabs, Tag } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import PageHeader from '../components/PageHeader';
import { errorText, isAbortError } from '../lib/api';
import { DEFAULT_SETTINGS, type NmsOverview, type NmsSettings } from '../lib/nms';
import { usePolling } from '../hooks/usePolling';
import OverviewTab from './nms/OverviewTab';
import DevicesTab from './nms/DevicesTab';
import AlertsTab from './nms/AlertsTab';
import ReconcileTab from './nms/ReconcileTab';
import LinksTab from './nms/LinksTab';
import AccessTab from './nms/AccessTab';
import SettingsTab from './nms/SettingsTab';
import DeviceDetail from './nms/DeviceDetail';

type TabKey = 'overview' | 'devices' | 'alerts' | 'reconcile' | 'links' | 'access' | 'settings';
const TAB_KEYS: TabKey[] = ['overview', 'devices', 'alerts', 'reconcile', 'links', 'access', 'settings'];

/** 网络管理入口：设备详情走 #/nms/devices/<id>?tab=… 深链，列表工作台走 #/nms?tab=…。 */
export default function NmsPage({ api, params = {}, deviceId = '', tab = '', onNavigate }: any) {
  if (deviceId) {
    return (
      <DeviceDetail
        api={api}
        deviceId={deviceId}
        tab={tab || 'overview'}
        onBack={() => onNavigate?.('nms', { params: { tab: 'devices' } })}
        onTabChange={(next: string) => onNavigate?.('nms', { deviceId, tab: next }, true)}
      />
    );
  }
  return <NmsWorkspace api={api} params={params} onNavigate={onNavigate} />;
}

function NmsWorkspace({ api, params = {}, onNavigate }: any) {
  const tabParam = TAB_KEYS.includes(params?.tab) ? (params.tab as TabKey) : null;
  const [tab, setTab] = useState<TabKey>(() => tabParam || 'overview');
  const [version, setVersion] = useState(0);
  const [overview, setOverview] = useState<NmsOverview | null>(null);
  const [settings, setSettings] = useState<NmsSettings>(DEFAULT_SETTINGS);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [syncing, setSyncing] = useState(false);

  const load = useCallback(async (signal?: AbortSignal) => {
    try {
      const ov = await api('/api/admin/nms/overview', signal ? { signal } : undefined);
      setOverview(ov || null);
      setSettings({ ...DEFAULT_SETTINGS, ...(ov?.settings || {}) });
      setError('');
      return true;
    } catch (reason) {
      if (!isAbortError(reason)) setError(errorText(reason));
      return false;
    } finally {
      setLoading(false);
    }
  }, [api]);

  const refresh = useCallback(() => setVersion((value) => value + 1), []);

  const syncNow = useCallback(async () => {
    setSyncing(true);
    try {
      const report = await api('/api/admin/nms/sync', { method: 'POST' });
      refresh();
      return report;
    } finally {
      setSyncing(false);
    }
  }, [api, refresh]);

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load, version]);

  // 深链参数变化时切换到目标标签；用户手动切换标签不写回 URL，因此不会被覆盖。
  const deepLinkKey = tabParam || '';
  useEffect(() => {
    if (tabParam) setTab(tabParam);
  }, [deepLinkKey]); // eslint-disable-line react-hooks/exhaustive-deps

  // 总览指标变化较慢：仅在总览标签启用 60 秒轮询（带抖动），避免多标签页集中撞后端锁。
  usePolling(() => load(), { intervalMs: 60_000, enabled: tab === 'overview', jitter: true });

  const openDevice = useCallback((id: number, nextTab = 'overview') => {
    onNavigate?.('nms', { deviceId: String(id), tab: nextTab });
  }, [onNavigate]);

  const header = (
    <PageHeader
      overline="NETWORK MANAGEMENT SYSTEM"
      title="网络管理"
      description="对接现有 LibreNMS 采集与告警引擎，融合资产台账、IPAM 与终端数据，提供接入端口定位、LLDP 链路与统一门户。"
      extra={
        <Space wrap size={8}>
          {overview && <Tag color="blue">{overview.devices.total} 台设备</Tag>}
          {overview && <Tag color={overview.devices.up > 0 ? 'green' : 'default'}>{overview.devices.up} 台在线</Tag>}
          {overview && overview.alerts.active > 0 && <Tag color="red">{overview.alerts.active} 条活动告警</Tag>}
          <Button icon={<ReloadOutlined />} loading={loading} onClick={refresh}>刷新</Button>
        </Space>
      }
    />
  );

  if (loading && !overview && !error) {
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
          title="无法读取网络管理数据"
          description={error}
          action={<Button size="small" onClick={refresh}>重试</Button>}
        />
      )}
      <Tabs
        className="nms-tabs"
        activeKey={tab}
        onChange={(key) => setTab(key as TabKey)}
        items={[
          {
            key: 'overview',
            label: '总览',
            children: (
              <OverviewTab
                overview={overview}
                onOpenTab={(next: string) => setTab(next as TabKey)}
                onOpenDevice={openDevice}
                onSync={syncNow}
                syncing={syncing}
              />
            ),
          },
          {
            key: 'devices',
            label: '设备',
            children: (
              <DevicesTab
                api={api}
                refreshKey={version}
                onOpenDevice={(id: number) => openDevice(id)}
                onOpenTab={(next: string) => setTab(next as TabKey)}
                onSync={syncNow}
                syncing={syncing}
                baseUrl={settings.base_url}
              />
            ),
          },
          {
            key: 'alerts',
            label: '告警',
            children: (
              <AlertsTab
                api={api}
                refreshKey={version}
                onChanged={refresh}
                onOpenDevice={(id: number) => openDevice(id, 'alerts')}
              />
            ),
          },
          {
            key: 'reconcile',
            label: '告警与对账',
            children: (
              <ReconcileTab
                api={api}
                refreshKey={version}
                onChanged={refresh}
                onOpenDevice={openDevice}
              />
            ),
          },
          {
            key: 'links',
            label: '链路',
            children: <LinksTab api={api} refreshKey={version} onOpenDevice={(id: number) => openDevice(id)} />,
          },
          {
            key: 'access',
            label: '接入定位',
            children: (
              <AccessTab
                api={api}
                baseUrl={settings.base_url}
                initialQuery={params?.q || ''}
                onOpenDevice={openDevice}
              />
            ),
          },
          {
            key: 'settings',
            label: '接入设置',
            children: (
              <SettingsTab
                api={api}
                settings={settings}
                onSaved={refresh}
                onSync={syncNow}
                syncing={syncing}
              />
            ),
          },
        ]}
      />
    </>
  );
}
