import { Alert, Button, Card, Progress, Tag, Typography } from 'antd';
import { ApartmentOutlined, CheckCircleOutlined, ThunderboltOutlined, WarningOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import Empty from '../../components/Empty';
import Stat from '../../components/Stat';
import { formatPercent, humanTime, relativeTime } from '../../lib/format';
import {
  alertDetailSummary,
  alertKindMeta,
  alertSubjectText,
  deviceStatusMeta,
  deviceTypeMeta,
  formatBps,
  severityMeta,
  type NmsAlert,
  type NmsDeviceSummary,
  type NmsOverview,
  type NmsTopInterface,
} from '../../lib/nms';

const { Text } = Typography;

interface OverviewTabProps {
  overview: NmsOverview | null;
  onOpenTab: (tab: string) => void;
  onOpenDevice: (id: number, tab?: string) => void;
}

export default function OverviewTab({ overview, onOpenTab, onOpenDevice }: OverviewTabProps) {
  if (!overview) {
    return <Empty title="暂无网络管理数据" description="读取总览失败或服务端尚未初始化，请稍后重试。" />;
  }
  const { devices, interfaces, alerts } = overview;
  const topColumns = [
    {
      title: '设备',
      width: 200,
      render: (_: unknown, row: NmsTopInterface) => (
        <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.device_id)}>{row.device_name || `设备 #${row.device_id}`}</Button>
      ),
    },
    {
      title: '端口',
      width: 160,
      render: (_: unknown, row: NmsTopInterface) => (
        <div>
          <b>{row.if_name || `#${row.if_index}`}</b>
          <div><Text type="secondary">ifIndex {row.if_index}</Text></div>
        </div>
      ),
    },
    { title: '链路速率', width: 110, render: (_: unknown, row: NmsTopInterface) => formatBps(row.speed_bps) },
    { title: '入向', width: 110, render: (_: unknown, row: NmsTopInterface) => formatBps(row.in_bps) },
    { title: '出向', width: 110, render: (_: unknown, row: NmsTopInterface) => formatBps(row.out_bps) },
    {
      title: '利用率',
      width: 190,
      render: (_: unknown, row: NmsTopInterface) => (
        <div className="nms-usage">
          <Progress percent={Math.min(100, Math.round(row.utilization_percent || 0))} size="small" showInfo={false} status={row.utilization_percent >= overview.settings.utilization_threshold ? 'exception' : 'normal'} />
          <span>{formatPercent(row.utilization_percent)}</span>
        </div>
      ),
    },
  ];
  const deviceColumns = [
    {
      title: '设备',
      width: 210,
      render: (_: unknown, row: NmsDeviceSummary) => (
        <div>
          <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.id)}>{row.name}</Button>
          <div><Text type="secondary">{row.mgmt_ip}</Text></div>
        </div>
      ),
    },
    {
      title: '类型',
      width: 100,
      render: (_: unknown, row: NmsDeviceSummary) => {
        const meta = deviceTypeMeta(row.device_type);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: '厂商 / 型号',
      width: 170,
      render: (_: unknown, row: NmsDeviceSummary) => [row.vendor, row.model].filter(Boolean).join(' ') || '—',
    },
    { title: '位置', width: 140, render: (_: unknown, row: NmsDeviceSummary) => row.location || '—' },
    {
      title: '状态',
      width: 90,
      render: (_: unknown, row: NmsDeviceSummary) => {
        const meta = deviceStatusMeta(row.status);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: '告警',
      width: 80,
      render: (_: unknown, row: NmsDeviceSummary) => row.active_alerts > 0 ? <Tag color="red">{row.active_alerts}</Tag> : <Text type="secondary">0</Text>,
    },
    {
      title: '最近轮询',
      width: 200,
      render: (_: unknown, row: NmsDeviceSummary) => (
        <div>
          <span title={row.last_poll_at || ''}>{relativeTime(row.last_poll_at)}</span>
          {row.last_error && <div><Text type="secondary" className="nms-ellipsis" title={row.last_error}>{row.last_error}</Text></div>}
        </div>
      ),
    },
    {
      title: '操作',
      width: 90,
      render: (_: unknown, row: NmsDeviceSummary) => <Button size="small" onClick={() => onOpenDevice(row.id)}>详情</Button>,
    },
  ];
  const alertColumns = [
    {
      title: '设备',
      width: 180,
      render: (_: unknown, row: NmsAlert) => (
        <div>
          <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.device_id, 'alerts')}>{row.device_name}</Button>
          <div><Text type="secondary">{row.device_ip}</Text></div>
        </div>
      ),
    },
    {
      title: '类型',
      width: 110,
      render: (_: unknown, row: NmsAlert) => {
        const meta = alertKindMeta(row.kind);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    { title: '对象', width: 130, render: (_: unknown, row: NmsAlert) => alertSubjectText(row) },
    {
      title: '级别',
      width: 80,
      render: (_: unknown, row: NmsAlert) => {
        const meta = severityMeta(row.severity);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: '详情',
      render: (_: unknown, row: NmsAlert) => <span className="nms-alert-detail" title={alertDetailSummary(row)}>{alertDetailSummary(row)}</span>,
    },
    {
      title: '最近发生',
      width: 150,
      render: (_: unknown, row: NmsAlert) => <span title={humanTime(row.last_seen_at)}>{relativeTime(row.last_seen_at)}</span>,
    },
  ];

  return (
    <>
      <div className="stat-grid">
        <Stat label="纳管网元" value={devices.total} description={`启用 ${devices.enabled} · 停用 ${Math.max(0, devices.total - devices.enabled)}`} icon={<ApartmentOutlined />} tone="blue" onClick={() => onOpenTab('devices')} actionLabel="查看网络设备" />
        <Stat label="在线设备" value={devices.up} description={`离线 ${devices.down} · 未知 ${devices.unknown}`} icon={<CheckCircleOutlined />} tone={devices.down > 0 ? 'orange' : 'green'} onClick={() => onOpenTab('devices')} actionLabel="查看网络设备" />
        <Stat label="物理端口在线" value={`${interfaces.physical_up}/${interfaces.physical_total}`} description={`Down ${interfaces.physical_down}`} icon={<ThunderboltOutlined />} tone={interfaces.physical_down > 0 ? 'orange' : 'blue'} onClick={() => onOpenTab('devices')} actionLabel="查看网络设备端口" />
        <Stat label="活动告警" value={alerts.active} description={`严重 ${alerts.critical} · 警告 ${alerts.warning} · 已确认 ${alerts.acknowledged}`} icon={<WarningOutlined />} tone={alerts.active > 0 ? 'orange' : 'green'} onClick={() => onOpenTab('alerts')} actionLabel="查看网络告警" />
      </div>
      {alerts.active > 0 && (
        <Alert
          style={{ marginBottom: 8 }}
          type={alerts.critical > 0 ? 'error' : 'warning'}
          showIcon
          title={`当前有 ${alerts.active} 条活动网络告警`}
          description={`严重 ${alerts.critical} 条，警告 ${alerts.warning} 条，其中已确认 ${alerts.acknowledged} 条；最近轮询 ${relativeTime(overview.last_poll_at)}。`}
          action={<Button size="small" onClick={() => onOpenTab('alerts')}>查看告警</Button>}
        />
      )}
      <Card
        className="inner-card"
        title="高利用率端口 Top 6"
        extra={<Button size="small" onClick={() => onOpenTab('devices')}>查看设备</Button>}
      >
        <DataTable
          columns={topColumns}
          dataSource={overview.top_interfaces || []}
          rowKey={(row: NmsTopInterface) => `${row.device_id}-${row.if_index}`}
          pagination={false}
          scroll={{ x: 900 }}
          empty="暂无端口利用率数据（需至少一次成功轮询且端口具备链路速率）"
        />
      </Card>
      <Card
        className="inner-card"
        title="最近轮询设备"
        extra={<Button size="small" onClick={() => onOpenTab('devices')}>全部设备</Button>}
      >
        <DataTable
          columns={deviceColumns}
          dataSource={overview.recent_devices || []}
          rowKey="id"
          pagination={false}
          scroll={{ x: 1080 }}
          empty="尚未纳管网络设备"
        />
      </Card>
      <Card
        className="inner-card"
        title="活动告警"
        extra={<Button size="small" onClick={() => onOpenTab('alerts')}>告警中心</Button>}
      >
        <DataTable
          columns={alertColumns}
          dataSource={overview.recent_alerts || []}
          rowKey="id"
          pagination={false}
          scroll={{ x: 920 }}
          empty="当前没有活动告警"
        />
      </Card>
    </>
  );
}
