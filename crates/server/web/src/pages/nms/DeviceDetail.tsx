import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Input, Modal, Skeleton, Space, Tabs, Tag, Typography } from 'antd';
import { ArrowLeftOutlined, ExportOutlined, LinkOutlined, ReloadOutlined, WarningOutlined } from '@ant-design/icons';
import PageHeader from '../../components/PageHeader';
import { InfoCard } from '../../components/InfoCard';
import Stat from '../../components/Stat';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime, relativeTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import { usePolling } from '../../hooks/usePolling';
import {
  assetMatchLabel,
  deviceStatusMeta,
  deviceTypeMeta,
  formatUptime,
  type NmsDevice,
} from '../../lib/nms';
import InterfacesPanel from './InterfacesPanel';
import DeviceAccessTab from './DeviceAccessTab';
import LinksTab from './LinksTab';
import AlertsTab from './AlertsTab';

const { Text } = Typography;
const DETAIL_TABS = ['overview', 'interfaces', 'access', 'links', 'metrics', 'alerts'];

interface DeviceDetailProps {
  api: any;
  deviceId: string;
  tab: string;
  onBack: () => void;
  onTabChange?: (tab: string) => void;
}

/** 网络设备详情：概况、端口、LLDP 链路、LibreNMS 图表入口与告警，随 URL ?tab= 深链切换。 */
export default function DeviceDetail({ api, deviceId, tab, onBack, onTabChange }: DeviceDetailProps) {
  const numericId = Number(deviceId);
  const validId = Number.isInteger(numericId) && numericId > 0;
  const [device, setDevice] = useState<NmsDevice | null>(null);
  const [deviceUrl, setDeviceUrl] = useState('');
  const [portsUrl, setPortsUrl] = useState('');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [version, setVersion] = useState(0);

  const [bindOpen, setBindOpen] = useState(false);
  const [bindQuery, setBindQuery] = useState('');
  const [assetOptions, setAssetOptions] = useState<{ value: string; label: string }[]>([]);
  const [assetLoading, setAssetLoading] = useState(false);
  const [binding, setBinding] = useState(false);

  const load = useCallback(async (silent: boolean, signal?: AbortSignal) => {
    if (!validId) return false;
    try {
      const data = await api(`/api/admin/nms/devices/${numericId}`, signal ? { signal } : undefined);
      setDevice(data?.device || null);
      setDeviceUrl(String(data?.device_url || ''));
      setPortsUrl(String(data?.ports_url || ''));
      setError('');
      return true;
    } catch (reason) {
      if (!isAbortError(reason)) {
        if (!silent) setError(errorText(reason));
        return false;
      }
      return false;
    } finally {
      if (!silent && !signal?.aborted) setLoading(false);
    }
  }, [api, numericId, validId]);

  useEffect(() => {
    if (!validId) {
      setLoading(false);
      setError('设备编号无效');
      return undefined;
    }
    const controller = new AbortController();
    setLoading(true);
    void load(false, controller.signal);
    return () => controller.abort();
  }, [load, validId, version]);

  usePolling(() => load(true), { intervalMs: 30_000, enabled: validId });

  useEffect(() => {
    if (!bindOpen) return undefined;
    const controller = new AbortController();
    const timer = window.setTimeout(async () => {
      setAssetLoading(true);
      try {
        const query = new URLSearchParams({ q: bindQuery.trim(), page: '1', page_size: '20' });
        const data = await api(`/api/admin/it-assets/assets?${query}`, { signal: controller.signal });
        const list = Array.isArray(data?.items) ? data.items : [];
        setAssetOptions(list.map((item: any) => ({
          value: String(item.epandian_id || item.asset_code || ''),
          label: `${item.asset_code || item.epandian_id || ''} · ${item.asset_name || ''}`,
        })).filter((item: { value: string }) => item.value));
      } catch (reason) {
        if (!isAbortError(reason)) Toast.error({ content: errorText(reason) });
      } finally {
        if (!controller.signal.aborted) setAssetLoading(false);
      }
    }, bindQuery ? 250 : 0);
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [api, bindOpen, bindQuery]);

  async function submitAsset(assetCode: string) {
    if (!validId) return;
    setBinding(true);
    try {
      await api(`/api/admin/nms/devices/${numericId}/asset`, {
        method: 'PUT',
        json: { asset_code: assetCode },
      });
      Toast.success({ content: assetCode ? '已手动关联资产' : '已解除资产关联' });
      setBindOpen(false);
      setVersion((value) => value + 1);
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setBinding(false);
    }
  }

  const statusMeta = deviceStatusMeta(device?.status);
  const header = (
    <PageHeader
      overline="NETWORK DEVICE"
      title={device?.name || (validId ? `网络设备 #${deviceId}` : '网络设备')}
      description={device
        ? `${device.mgmt_ip || device.hostname} · ${deviceTypeMeta(device.device_type).label} · ${[device.vendor, device.model].filter(Boolean).join(' ') || '厂商型号未知'}`
        : '查看从 LibreNMS 同步的网络设备状态、端口、链路与告警。'}
      extra={
        <Space wrap size={8}>
          {device && <Tag color={statusMeta.color}>{statusMeta.label}</Tag>}
          {deviceUrl && (
            <Button icon={<ExportOutlined />} href={deviceUrl} target="_blank" rel="noreferrer">在 LibreNMS 打开</Button>
          )}
          <Button icon={<ReloadOutlined />} loading={loading} disabled={!validId} onClick={() => setVersion((value) => value + 1)}>刷新</Button>
          <Button icon={<ArrowLeftOutlined />} onClick={onBack}>返回设备列表</Button>
        </Space>
      }
    />
  );

  if (!validId || (!device && error)) {
    return (
      <>
        {header}
        <Alert
          type="error"
          showIcon
          title="无法读取网络设备"
          description={error || '设备编号无效'}
          action={<Button size="small" onClick={onBack}>返回设备列表</Button>}
        />
      </>
    );
  }

  if (loading && !device) {
    return (
      <>
        {header}
        <Card className="inner-card"><Skeleton active paragraph={{ rows: 6 }} /></Card>
      </>
    );
  }

  if (!device) return <>{header}</>;

  const activeTab = DETAIL_TABS.includes(tab) ? tab : 'overview';
  const deviceItems: any[] = [
    ['主机名 (hostname)', device.hostname],
    ['管理地址', device.mgmt_ip || '—'],
    ['系统名称', device.system_name || '—'],
    ['设备类型', <Tag key="type" color={deviceTypeMeta(device.device_type).color}>{deviceTypeMeta(device.device_type).label}</Tag>],
    ['厂商', device.vendor || '—'],
    ['型号', device.model || '—'],
    ['序列号', device.serial || '—'],
    ['系统 / 版本', [device.os, device.os_version].filter(Boolean).join(' ') || '—'],
    ['位置', device.location || '—'],
    ['设备状态', <Tag key="status" color={statusMeta.color}>{statusMeta.label}</Tag>],
    ['停用 / 忽略', `${device.disabled ? '已停用' : '未停用'} / ${device.ignored ? '已忽略' : '未忽略'}`],
    ['最近轮询', device.last_polled_at ? `${humanTime(device.last_polled_at)}（${relativeTime(device.last_polled_at)}）` : '—'],
    ['运行时长', formatUptime(device.uptime_sec)],
    ['资产编码', device.asset_code || '—'],
    ['资产名称', device.asset_name || '—'],
    ['关联方式', device.asset_code ? `${assetMatchLabel(device.asset_match)}${device.asset_override ? '（人工覆盖）' : ''}` : '—'],
    ['IPAM 备注', device.ipam_notes || '—'],
    ['系统描述 (sysDescr)', device.sys_descr || '—', 2],
    ['系统联系人 (sysContact)', device.sys_contact || '—'],
    ['sysObjectID', device.sys_object_id || '—'],
    ['LibreNMS 备注', device.notes || '—', 2],
    ['快照同步时间', humanTime(device.synced_at)],
  ];

  const overview = (
    <>
      {device.active_alerts > 0 && (
        <Alert
          style={{ marginBottom: 8 }}
          type="warning"
          showIcon
          title={`该设备当前有 ${device.active_alerts} 条活动告警`}
          description="告警由 LibreNMS 规则产生；可在“告警”页查看并本地确认。"
          action={<Button size="small" onClick={() => onTabChange?.('alerts')}>查看告警</Button>}
        />
      )}
      <div className="stat-grid">
        <Stat
          label="物理端口在线"
          value={`${Math.max(0, device.ports_total - device.ports_down)}/${device.ports_total}`}
          description={`Down ${device.ports_down}`}
          icon={<LinkOutlined />}
          tone={device.ports_down > 0 ? 'orange' : 'blue'}
          onClick={() => onTabChange?.('interfaces')}
          actionLabel="查看端口列表"
        />
        <Stat
          label="活动告警"
          value={device.active_alerts}
          description="点击查看该设备告警"
          icon={<WarningOutlined />}
          tone={device.active_alerts > 0 ? 'orange' : 'green'}
          onClick={() => onTabChange?.('alerts')}
          actionLabel="查看设备告警"
        />
        <Stat
          label="资产关联"
          value={device.asset_code || '未关联'}
          description={device.asset_code ? `${assetMatchLabel(device.asset_match)}${device.asset_override ? ' · 人工覆盖' : ''}` : '可按序列号或管理 IP 自动匹配'}
          icon={<LinkOutlined />}
          tone={device.asset_code ? 'green' : 'blue'}
          actionLabel="调整关联"
          onClick={() => { setBindQuery(''); setBindOpen(true); }}
        />
        <Stat
          label="运行时长"
          value={formatUptime(device.uptime_sec)}
          description={`最近轮询 ${relativeTime(device.last_polled_at)}`}
          icon={<ReloadOutlined />}
          tone="blue"
        />
      </div>
      <InfoCard
        title="设备信息"
        description="由 LibreNMS 同步的系统信息及 Furnace 关联的资产 / IPAM 信息"
        column={2}
        items={deviceItems}
      />
    </>
  );

  const metricsCard = (
    <Card className="inner-card" title="LibreNMS 性能图表">
      <Space orientation="vertical" size="small">
        <Text>端口流量、错包、CPU / 内存 / 温度等历史 RRD 趋势与告警规则由现有 LibreNMS 提供，Furnace 不再重复采集与存储指标采样。</Text>
        <Space wrap size={8}>
          {deviceUrl && <Button icon={<ExportOutlined />} href={deviceUrl} target="_blank" rel="noreferrer">打开设备图表与传感器</Button>}
          {portsUrl && <Button icon={<ExportOutlined />} href={portsUrl} target="_blank" rel="noreferrer">打开 LibreNMS 端口视图</Button>}
        </Space>
      </Space>
    </Card>
  );

  return (
    <>
      {header}
      <Tabs
        className="nms-tabs detail-tabs"
        activeKey={activeTab}
        onChange={(key) => onTabChange?.(key)}
        items={[
          { key: 'overview', label: '概况', children: overview },
          { key: 'interfaces', label: `端口（${device.ports_total}）`, children: <InterfacesPanel api={api} deviceId={numericId} version={version} /> },
          { key: 'access', label: '接入终端', children: <DeviceAccessTab api={api} deviceId={numericId} version={version} /> },
          { key: 'links', label: 'LLDP 链路', children: <LinksTab api={api} refreshKey={version} deviceId={numericId} /> },
          { key: 'metrics', label: '指标趋势', children: metricsCard },
          { key: 'alerts', label: `告警（${device.active_alerts}）`, children: <AlertsTab api={api} deviceId={numericId} refreshKey={version} onChanged={() => setVersion((value) => value + 1)} /> },
        ]}
      />
      <Text type="secondary" className="nms-form-hint">
        提示：设备采集与告警规则请在 LibreNMS 维护；资产关联可在上方“资产关联”卡片或设备详情中人工调整，人工关联优先于自动匹配。
      </Text>
      <Modal
        open={bindOpen}
        title="手动关联资产"
        onCancel={() => { if (!binding) setBindOpen(false); }}
        footer={null}
        destroyOnHidden
      >
        <Space orientation="vertical" size="small" style={{ width: '100%' }}>
          <Text type="secondary">输入资产编码、名称或搜索关键字选择 IT 资产；人工关联后将覆盖自动匹配结果，且下一次同步不会被覆盖。</Text>
          <Input.Search
            allowClear
            loading={assetLoading}
            placeholder="搜索资产编码或名称"
            value={bindQuery}
            onChange={(event) => setBindQuery(event.target.value)}
            onSearch={() => undefined}
          />
          <div className="nms-skipped-list">
            {assetOptions.map((option) => (
              <div key={option.value} className="nms-skipped-row">
                <Button
                  size="small"
                  type="link"
                  className="nms-link"
                  loading={binding}
                  onClick={() => void submitAsset(option.value)}
                >
                  {option.label}
                </Button>
              </div>
            ))}
            {!assetLoading && assetOptions.length === 0 && <Text type="secondary">未找到匹配资产</Text>}
          </div>
          {device.asset_code && (
            <Button danger loading={binding} onClick={() => void submitAsset('')}>解除当前资产关联（{device.asset_code}）</Button>
          )}
        </Space>
      </Modal>
    </>
  );
}
