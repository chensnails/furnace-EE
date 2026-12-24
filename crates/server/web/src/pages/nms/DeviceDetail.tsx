import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Skeleton, Space, Tabs, Tag, Typography } from 'antd';
import {
  ApiOutlined,
  ArrowLeftOutlined,
  ClockCircleOutlined,
  ExclamationCircleOutlined,
  ReloadOutlined,
  ThunderboltOutlined,
  WarningOutlined,
} from '@ant-design/icons';
import PageHeader from '../../components/PageHeader';
import { InfoCard } from '../../components/InfoCard';
import Stat from '../../components/Stat';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime, relativeTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import { usePolling } from '../../hooks/usePolling';
import {
  deviceStatusMeta,
  deviceTypeMeta,
  formatUptime,
  pollReportText,
  probeSummary,
  type NmsDevice,
  type NmsProbeResult,
} from '../../lib/nms';
import InterfacesPanel from './InterfacesPanel';
import MetricsPanel from './MetricsPanel';
import AlertsTab from './AlertsTab';

const { Text } = Typography;
const DETAIL_TABS = ['overview', 'interfaces', 'metrics', 'alerts'];

interface DeviceDetailProps {
  api: any;
  deviceId: string;
  tab: string;
  onBack: () => void;
  onTabChange?: (tab: string) => void;
  onOpenDevice?: (id: number) => void;
}

/** 网络设备详情：概况、端口、指标趋势与设备告警，随 URL ?tab= 深链切换。 */
export default function DeviceDetail({ api, deviceId, tab, onBack, onTabChange }: DeviceDetailProps) {
  const numericId = Number(deviceId);
  const validId = Number.isInteger(numericId) && numericId > 0;
  const [device, setDevice] = useState<NmsDevice | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [version, setVersion] = useState(0);
  const [polling, setPolling] = useState(false);
  const [probing, setProbing] = useState(false);
  const [probeResult, setProbeResult] = useState<NmsProbeResult | null>(null);

  const load = useCallback(async (silent: boolean, signal?: AbortSignal) => {
    if (!validId) return false;
    try {
      const data = await api(`/api/admin/nms/devices/${numericId}`, signal ? { signal } : undefined);
      setDevice(data || null);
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

  async function pollNow() {
    if (!validId) return;
    setPolling(true);
    try {
      const report = await api(`/api/admin/nms/devices/${numericId}/poll`, { method: 'POST' });
      const content = pollReportText(report);
      if (report?.ok) Toast.success({ content });
      else Toast.warning({ content });
      setVersion((value) => value + 1);
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setPolling(false);
    }
  }

  async function probeSystem() {
    if (!validId) return;
    setProbing(true);
    try {
      const result = await api(`/api/admin/nms/devices/${numericId}/probe`, { method: 'POST' });
      setProbeResult(result);
      if (result?.ok) Toast.success({ content: probeSummary(result) });
      else Toast.warning({ content: result?.error || '探测失败' });
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setProbing(false);
    }
  }

  const statusMeta = deviceStatusMeta(device?.status);
  const header = (
    <PageHeader
      overline="NETWORK DEVICE"
      title={device?.name || (validId ? `网络设备 #${deviceId}` : '网络设备')}
      description={device
        ? `${device.mgmt_ip} · ${deviceTypeMeta(device.device_type).label} · ${[device.vendor, device.model].filter(Boolean).join(' ') || '厂商型号未知'}`
        : '查看网络设备状态、端口、指标趋势与告警。'}
      extra={
        <Space wrap size={8}>
          {device && <Tag color={statusMeta.color}>{statusMeta.label}</Tag>}
          <Button icon={<ReloadOutlined />} loading={polling} disabled={!validId} onClick={() => void pollNow()}>立即轮询</Button>
          <Button icon={<ApiOutlined />} loading={probing} disabled={!validId} onClick={() => void probeSystem()}>探测系统信息</Button>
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
    ['管理地址', device.mgmt_ip],
    ['设备类型', <Tag key="type" color={deviceTypeMeta(device.device_type).color}>{deviceTypeMeta(device.device_type).label}</Tag>],
    ['厂商', device.vendor || '—'],
    ['型号', device.model || '—'],
    ['序列号', device.serial || '—'],
    ['系统版本', device.os_version || '—'],
    ['位置', device.location || '—'],
    ['机柜', device.rack || '—'],
    ['设备状态', <Tag key="status" color={statusMeta.color}>{statusMeta.label}</Tag>],
    ['自动轮询', device.enabled ? '启用' : '停用'],
    ['轮询间隔', `${device.effective_poll_interval_sec} 秒${device.poll_interval_sec > 0 ? '（设备自定义）' : '（全局默认）'}`],
    ['SNMP 凭证', device.credential_name || '未绑定'],
    ['最近轮询', device.last_poll_at ? `${humanTime(device.last_poll_at)}（${relativeTime(device.last_poll_at)}）` : '—'],
    ['最近成功', humanTime(device.last_success_at)],
    ['连续失败次数', device.consecutive_failures],
    ['运行时长', formatUptime(device.uptime_seconds)],
    ['系统位置 (sysLocation)', device.sys_location || '—'],
    ['系统联系人 (sysContact)', device.sys_contact || '—'],
    ['sysObjectID', device.sys_object_id || '—'],
    ['创建时间', humanTime(device.created_at)],
    ['更新时间', humanTime(device.updated_at)],
    ['系统描述 (sysDescr)', device.sys_descr || '—', 2],
    ['备注', device.notes || '—', 2],
  ];

  const overview = (
    <>
      {device.last_error && (
        <Alert
          style={{ marginBottom: 8 }}
          type={device.status === 'down' ? 'error' : 'warning'}
          showIcon
          title="最近一次轮询错误"
          description={device.last_error}
        />
      )}
      {device.active_alerts > 0 && (
        <Alert
          style={{ marginBottom: 8 }}
          type="warning"
          showIcon
          title={`该设备当前有 ${device.active_alerts} 条活动告警`}
          action={<Button size="small" onClick={() => onTabChange?.('alerts')}>查看告警</Button>}
        />
      )}
      {probeResult && (
        probeResult.ok ? (
          <Alert
            style={{ marginBottom: 8 }}
            type="success"
            showIcon
            closable
            onClose={() => setProbeResult(null)}
            title={`系统探测成功：${probeSummary(probeResult)}`}
            description={
              <div className="nms-probe-box">
                <div>识别结果：{deviceTypeMeta(probeResult.identification?.device_type).label} · {[probeResult.identification?.vendor, probeResult.identification?.model].filter(Boolean).join(' ') || '未识别厂商型号'}</div>
                <div>系统名称：{probeResult.system?.name || '—'} · 位置：{probeResult.system?.location || '—'} · 联系人：{probeResult.system?.contact || '—'}</div>
                <div>sysObjectID：{probeResult.system?.object_id || '—'} · 运行时长：{formatUptime(probeResult.system?.uptime_seconds)}</div>
                <div>系统描述：{probeResult.system?.descr || '—'}</div>
              </div>
            }
          />
        ) : (
          <Alert
            style={{ marginBottom: 8 }}
            type="error"
            showIcon
            closable
            onClose={() => setProbeResult(null)}
            title="系统探测失败"
            description={probeResult.error || '设备未响应 SNMP 请求'}
          />
        )
      )}
      <div className="stat-grid">
        <Stat
          label="物理端口在线"
          value={`${device.interfaces_up}/${device.physical_interfaces}`}
          description={`Down ${device.interfaces_down} · 全部接口 ${device.interfaces_total}`}
          icon={<ThunderboltOutlined />}
          tone={device.interfaces_down > 0 ? 'orange' : 'blue'}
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
          label="连续失败次数"
          value={device.consecutive_failures}
          description={`最近成功 ${relativeTime(device.last_success_at)}`}
          icon={<ExclamationCircleOutlined />}
          tone={device.consecutive_failures > 0 ? 'orange' : 'blue'}
        />
        <Stat
          label="运行时长"
          value={formatUptime(device.uptime_seconds)}
          description={`最近轮询 ${relativeTime(device.last_poll_at)}`}
          icon={<ClockCircleOutlined />}
          tone="blue"
        />
      </div>
      <InfoCard title="设备信息" description="现场登记信息与最近一次 SNMP 采集到的系统信息" column={2} items={deviceItems} />
    </>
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
          { key: 'interfaces', label: `端口（${device.physical_interfaces}）`, children: <InterfacesPanel api={api} deviceId={numericId} version={version} /> },
          { key: 'metrics', label: '指标趋势', children: <MetricsPanel api={api} deviceId={numericId} version={version} /> },
          { key: 'alerts', label: `告警（${device.active_alerts}）`, children: <AlertsTab api={api} deviceId={numericId} refreshKey={version} onChanged={() => setVersion((value) => value + 1)} /> },
        ]}
      />
      <Text type="secondary" className="nms-form-hint">
        提示：手工修改设备信息或更换凭证请在设备列表中编辑；“探测系统信息”只读取 SNMP 系统组，不会修改台账。
      </Text>
    </>
  );
}
