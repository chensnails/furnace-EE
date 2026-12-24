import { Alert, Button, Card, Space, Tag, Typography } from 'antd';
import {
  ApartmentOutlined,
  CheckCircleOutlined,
  LinkOutlined,
  SyncOutlined,
  ThunderboltOutlined,
  WarningOutlined,
} from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import Empty from '../../components/Empty';
import Stat from '../../components/Stat';
import { humanTime, relativeTime } from '../../lib/format';
import {
  alertSummary,
  assetMatchLabel,
  deviceStatusMeta,
  deviceTypeMeta,
  formatSpeed,
  severityMeta,
  syncStatusMeta,
  type NmsAlert,
  type NmsDevice,
  type NmsDownPort,
  type NmsOverview,
} from '../../lib/nms';

const { Text } = Typography;

interface OverviewTabProps {
  overview: NmsOverview | null;
  onOpenTab: (tab: string) => void;
  onOpenDevice: (id: number, tab?: string) => void;
  onSync?: () => Promise<unknown>;
  syncing?: boolean;
}

export default function OverviewTab({ overview, onOpenTab, onOpenDevice, onSync, syncing }: OverviewTabProps) {
  if (!overview) {
    return <Empty title="暂无网络管理数据" description="读取总览失败或服务端尚未完成 LibreNMS 同步，请稍后重试。" />;
  }
  const { devices, interfaces, links, alerts, settings } = overview;
  const syncMeta = syncStatusMeta(settings.last_sync_status);
  const downPortColumns = [
    {
      title: '设备',
      width: 200,
      render: (_: unknown, row: NmsDownPort) => (
        <div>
          <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.device_id, 'interfaces')}>{row.device_name || `设备 #${row.device_id}`}</Button>
          <div><Text type="secondary">{row.device_ip}</Text></div>
        </div>
      ),
    },
    { title: '端口', width: 170, render: (_: unknown, row: NmsDownPort) => <b>{row.name}</b> },
    { title: '链路速率', width: 110, render: (_: unknown, row: NmsDownPort) => formatSpeed(row.speed_bps) },
    {
      title: '状态',
      width: 90,
      render: () => <Tag color="red">Down</Tag>,
    },
    {
      title: '最近轮询',
      width: 180,
      render: (_: unknown, row: NmsDownPort) => <span title={humanTime(row.last_polled_at)}>{relativeTime(row.last_polled_at)}</span>,
    },
  ];
  const deviceColumns = [
    {
      title: '设备',
      width: 210,
      render: (_: unknown, row: NmsDevice) => (
        <div>
          <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.id)}>{row.name}</Button>
          <div><Text type="secondary">{row.mgmt_ip || row.hostname}</Text></div>
        </div>
      ),
    },
    {
      title: '类型',
      width: 100,
      render: (_: unknown, row: NmsDevice) => {
        const meta = deviceTypeMeta(row.device_type);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: '厂商 / 型号',
      width: 170,
      render: (_: unknown, row: NmsDevice) => [row.vendor, row.model].filter(Boolean).join(' ') || '—',
    },
    {
      title: '资产关联',
      width: 160,
      render: (_: unknown, row: NmsDevice) => row.asset_code
        ? (
          <div>
            <b>{row.asset_code}</b>
            <div><Text type="secondary">{assetMatchLabel(row.asset_match)}</Text></div>
          </div>
        )
        : <Text type="secondary">未关联</Text>,
    },
    {
      title: '状态',
      width: 90,
      render: (_: unknown, row: NmsDevice) => {
        const meta = deviceStatusMeta(row.status);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: 'Down 端口',
      width: 100,
      render: (_: unknown, row: NmsDevice) => row.ports_down > 0
        ? <Tag color="orange">{row.ports_down}/{row.ports_total}</Tag>
        : <Text type="secondary">0/{row.ports_total}</Text>,
    },
    {
      title: '告警',
      width: 76,
      render: (_: unknown, row: NmsDevice) => row.active_alerts > 0 ? <Tag color="red">{row.active_alerts}</Tag> : <Text type="secondary">0</Text>,
    },
    {
      title: '最近轮询',
      width: 180,
      render: (_: unknown, row: NmsDevice) => <span title={humanTime(row.last_polled_at)}>{relativeTime(row.last_polled_at)}</span>,
    },
    {
      title: '操作',
      width: 82,
      render: (_: unknown, row: NmsDevice) => <Button size="small" onClick={() => onOpenDevice(row.id)}>详情</Button>,
    },
  ];
  const alertColumns = [
    {
      title: '设备',
      width: 180,
      render: (_: unknown, row: NmsAlert) => (
        <div>
          <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.device_id, 'alerts')}>{row.device_name || `设备 #${row.device_id}`}</Button>
          <div><Text type="secondary">{row.device_ip}</Text></div>
        </div>
      ),
    },
    { title: '规则', width: 170, render: (_: unknown, row: NmsAlert) => row.rule_name || '—' },
    {
      title: '级别',
      width: 80,
      render: (_: unknown, row: NmsAlert) => {
        const meta = severityMeta(row.severity);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    { title: '详情', render: (_: unknown, row: NmsAlert) => <span className="nms-alert-detail" title={alertSummary(row)}>{alertSummary(row)}</span> },
    {
      title: '发生时间',
      width: 170,
      render: (_: unknown, row: NmsAlert) => <span title={humanTime(row.timestamp)}>{relativeTime(row.timestamp)}</span>,
    },
  ];

  const showNotConfigured = !settings.base_url || !settings.token_configured || devices.total === 0;
  return (
    <>
      <div className="stat-grid">
        <Stat label="同步设备" value={devices.total} description={`在线 ${devices.up} · 离线 ${devices.down} · 已关联资产 ${devices.linked_assets}`} icon={<ApartmentOutlined />} tone="blue" onClick={() => onOpenTab('devices')} actionLabel="查看网络设备" />
        <Stat label="物理端口" value={`${interfaces.physical_up}/${interfaces.physical_total}`} description={`Down ${interfaces.physical_down}`} icon={<ThunderboltOutlined />} tone={interfaces.physical_down > 0 ? 'orange' : 'green'} onClick={() => onOpenTab('devices')} actionLabel="查看设备端口" />
        <Stat label="LLDP 链路" value={links.active} description="来自 LibreNMS 链路发现" icon={<LinkOutlined />} tone="blue" onClick={() => onOpenTab('links')} actionLabel="查看链路视图" />
        <Stat label="活动告警" value={alerts.active} description={`已确认 ${alerts.acknowledged} · 由 LibreNMS 产生`} icon={<WarningOutlined />} tone={alerts.active > 0 ? 'orange' : 'green'} onClick={() => onOpenTab('alerts')} actionLabel="查看网络告警" />
      </div>
      {showNotConfigured ? (
        <Alert
          style={{ marginBottom: 8 }}
          type="info"
          showIcon
          title="尚未完成 LibreNMS 接入或首次同步"
          description="在“接入设置”中填写 LibreNMS 服务地址与只读 API 令牌，测试连接后执行同步，即可在此查看设备、端口、LLDP 链路与告警。"
          action={
            <Space size={8}>
              <Button size="small" type="primary" onClick={() => onOpenTab('settings')}>去配置接入</Button>
              {onSync && <Button size="small" loading={syncing} onClick={() => void onSync()}>立即同步</Button>}
            </Space>
          }
        />
      ) : (
        <Alert
          style={{ marginBottom: 8 }}
          type={settings.last_sync_status === 'error' ? 'error' : 'success'}
          showIcon
          title={`LibreNMS ${settings.server_version || ''} · 同步状态：${syncMeta.label}`}
          description={
            settings.last_sync_status === 'error'
              ? `最近同步失败：${settings.last_sync_error || '未知错误'}；已保留上一次成功同步的只读快照。`
              : `服务端 ${settings.server_devices} 台设备 / ${settings.server_ports} 个端口 / ${settings.server_sensors} 个传感器；最近同步 ${humanTime(settings.last_sync_at)}（${relativeTime(settings.last_sync_at)}）。`
          }
          action={
            <Space size={8}>
              {onSync && <Button size="small" icon={<SyncOutlined />} loading={syncing} onClick={() => void onSync()}>立即同步</Button>}
              <Button size="small" onClick={() => onOpenTab('settings')}>接入设置</Button>
            </Space>
          }
        />
      )}
      {overview.access && (
        <Card
          className="inner-card"
          size="small"
          title="终端接入定位"
          extra={<Button size="small" onClick={() => onOpenTab('access')}>打开接入定位</Button>}
        >
          <Space wrap size={16}>
            <Text>FDB 学习 <b>{overview.access.mac_addresses}</b> 个终端 MAC</Text>
            <Text>已识别终端 <b>{overview.access.known_macs}</b> / {overview.access.total_client_macs}</Text>
            <Text>定位覆盖率 <b>{overview.access.coverage_percent}%</b></Text>
            <Text type="secondary">FDB 同步 {relativeTime(overview.access.fdb_synced_at)}</Text>
          </Space>
        </Card>
      )}
      <Card
        className="inner-card"
        title="Down 物理端口 Top 8"
        extra={<Button size="small" onClick={() => onOpenTab('devices')}>查看设备</Button>}
      >
        <DataTable
          columns={downPortColumns}
          dataSource={overview.down_ports || []}
          rowKey="id"
          pagination={false}
          scroll={{ x: 750 }}
          empty="当前没有 Down 状态的物理端口"
        />
      </Card>
      <Card
        className="inner-card"
        title="最近同步设备"
        extra={<Button size="small" onClick={() => onOpenTab('devices')}>全部设备</Button>}
      >
        <DataTable
          columns={deviceColumns}
          dataSource={overview.recent_devices || []}
          rowKey="id"
          pagination={false}
          scroll={{ x: 1280 }}
          empty="尚未同步到网络设备"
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
      <Text type="secondary" className="nms-form-hint">
        <CheckCircleOutlined /> 设备、端口、链路与告警数据均由现有 LibreNMS 只读同步产生；Furnace 负责资产关联、IPAM 备注与统一门户。
      </Text>
    </>
  );
}
