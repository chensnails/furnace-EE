import { Alert, Button, Card, Progress, Space, Tag, Typography } from 'antd';
import { ApartmentOutlined, CheckCircleOutlined, GlobalOutlined, WarningOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import Stat from '../../components/Stat';
import { formatPercent, humanTime } from '../../lib/format';
import type {
  IpamCapacityAlert,
  IpamConflict,
  IpamDashboard,
  IpamNetwork,
  IpamScanTask,
  IpamThreshold,
} from './types';
import { taskMeta, usagePercent } from './types';

const { Text } = Typography;

interface OverviewTabProps {
  dashboard: IpamDashboard;
  networks: IpamNetwork[];
  thresholds: IpamThreshold[];
  alerts: IpamCapacityAlert[];
  conflicts: IpamConflict[];
  tasks: IpamScanTask[];
  onGoTab: (tab: string, networkId?: number) => void;
}

export default function OverviewTab({ dashboard, networks, thresholds, alerts, conflicts, tasks, onGoTab }: OverviewTabProps) {
  const thresholdMap = new Map(thresholds.map((item) => [item.network_id, item.threshold]));
  const columns = [
    {
      title: '网段',
      width: 220,
      render: (_: unknown, row: IpamNetwork) => (
        <div>
          <b>{row.cidr}</b>
          {row.name && <div><Text type="secondary">{row.name}</Text></div>}
        </div>
      ),
    },
    {
      title: '站点 / VLAN',
      width: 160,
      render: (_: unknown, row: IpamNetwork) => `${row.site || '—'}${row.vlan ? ` · VLAN ${row.vlan}` : ''}`,
    },
    { title: '地址数', dataIndex: 'total', width: 100 },
    { title: '已使用', dataIndex: 'used', width: 100 },
    {
      title: '使用率',
      width: 200,
      render: (_: unknown, row: IpamNetwork) => {
        const percent = usagePercent(row.used, row.total);
        const threshold = thresholdMap.get(row.id) ?? 80;
        return (
          <div className="ipam-usage">
            <Progress
              percent={percent}
              size="small"
              showInfo={false}
              status={percent >= 100 ? 'exception' : percent >= threshold ? 'active' : 'normal'}
            />
            <span>{formatPercent(percent)}</span>
            {percent >= threshold && <Tag color={percent >= 100 ? 'red' : 'orange'}>告警</Tag>}
          </div>
        );
      },
    },
    { title: '隔离', dataIndex: 'quarantine', width: 80 },
    {
      title: '操作',
      width: 190,
      render: (_: unknown, row: IpamNetwork) => (
        <Space size={4} wrap>
          <Button size="small" onClick={() => onGoTab('addresses', row.id)}>查看地址</Button>
          <Button size="small" type="link" onClick={() => onGoTab('policies')}>阈值 {thresholdMap.get(row.id) ?? 80}%</Button>
        </Space>
      ),
    },
  ];
  const taskColumns = [
    { title: '网段', dataIndex: 'cidr', width: 150 },
    {
      title: '状态',
      dataIndex: 'status',
      width: 100,
      render: (value: string) => {
        const meta = taskMeta(value);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: '进度',
      width: 160,
      render: (_: unknown, row: IpamScanTask) => `${row.scanned ?? 0} / ${row.total ?? 0}`,
    },
    { title: '在线', dataIndex: 'online', width: 80 },
    { title: '开始时间', dataIndex: 'created_at', width: 170, render: humanTime },
  ];
  const runningTasks = tasks.filter((task) => task.status === 'queued' || task.status === 'running').length;

  return (
    <>
      <div className="stat-grid">
        <Stat label="网段数量" value={dashboard?.networks ?? 0} description="已纳管 CIDR 网段" icon={<ApartmentOutlined />} tone="blue" />
        <Stat label="IP 地址总数" value={dashboard?.addresses ?? 0} description="含可用、已分配、预留与隔离" icon={<GlobalOutlined />} tone="blue" />
        <Stat label="已使用" value={dashboard?.used ?? 0} description={`使用率 ${formatPercent(dashboard?.utilization)}`} icon={<WarningOutlined />} tone="orange" />
        <Stat label="可用地址" value={dashboard?.available ?? 0} description={`预留 ${dashboard?.reserved ?? 0} · 隔离 ${dashboard?.quarantine ?? 0}`} icon={<CheckCircleOutlined />} tone="green" />
      </div>
      <Space orientation="vertical" size="small" style={{ width: '100%', marginBottom: 8 }}>
        {alerts.length > 0 && (
          <Alert
            type="warning"
            showIcon
            title={`容量告警（${alerts.length} 个网段达到阈值）`}
            description={
              <Space wrap size={4}>
                {alerts.map((item) => (
                  <Tag key={item.network_id} color="orange">
                    {item.name ? `${item.name} · ` : ''}{item.cidr}：{item.used}/{item.total}（{formatPercent(item.percent)} ≥ {item.threshold}%）
                  </Tag>
                ))}
              </Space>
            }
            action={<Button size="small" onClick={() => onGoTab('policies')}>调整阈值</Button>}
          />
        )}
        {conflicts.length > 0 && (
          <Alert
            type="error"
            showIcon
            title={`发现 ${conflicts.length} 个跨网段重复地址`}
            description={
              <Space wrap size={4}>
                {conflicts.slice(0, 8).map((item) => (
                  <Tag key={item.address} color="red">{item.address} · {item.networks.join(' / ')}</Tag>
                ))}
                {conflicts.length > 8 && <Text type="secondary">等共 {conflicts.length} 条</Text>}
              </Space>
            }
            action={<Button size="small" onClick={() => onGoTab('addresses')}>查看地址</Button>}
          />
        )}
      </Space>
      <Card
        className="inner-card"
        title="网段使用情况"
        extra={<Button size="small" onClick={() => onGoTab('networks')}>管理网段</Button>}
      >
        <DataTable
          columns={columns}
          dataSource={networks}
          rowKey="id"
          pagination={false}
          scroll={{ x: 1080 }}
          empty="尚未创建网段"
        />
      </Card>
      <Card
        className="inner-card"
        title="最近探测任务"
        extra={
          <Space size={8}>
            {runningTasks > 0 && <Tag color="processing">{runningTasks} 个任务进行中</Tag>}
            <Button size="small" onClick={() => onGoTab('probe')}>进入探测中心</Button>
          </Space>
        }
      >
        <DataTable
          columns={taskColumns}
          dataSource={tasks.slice(0, 5)}
          rowKey="id"
          pagination={false}
          scroll={{ x: 680 }}
          empty="暂无探测任务"
        />
      </Card>
    </>
  );
}
