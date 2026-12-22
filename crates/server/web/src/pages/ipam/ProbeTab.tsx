import { useEffect, useState } from 'react';
import { Button, Card, InputNumber, Modal, Progress, Select, Space, Tag, Typography } from 'antd';
import { ThunderboltOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText } from '../../lib/api';
import { tablePagination } from '../../lib/constants';
import { humanTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import type { IpamNetwork, IpamScanResult, IpamScanTask } from './types';
import { methodLabel, taskMeta } from './types';

const { Text } = Typography;

interface ProbeTabProps {
  api: (path: string, options?: any) => Promise<any>;
  networks: IpamNetwork[];
  tasks: IpamScanTask[];
  activeTask: IpamScanTask | null;
  scanSaving: boolean;
  onStartScan: (networkId: number, maxHosts: number) => Promise<boolean>;
  onRefresh: () => void;
}

const RESULT_COLUMNS = [
  { title: 'IP 地址', dataIndex: 'address', width: 170 },
  {
    title: '状态',
    dataIndex: 'online',
    width: 100,
    render: (value: boolean) => (value ? <Tag color="success">在线</Tag> : <Tag>未响应</Tag>),
  },
  { title: 'MAC 地址', dataIndex: 'mac', width: 170, render: (value: string) => value || '—' },
  { title: '探测方式', dataIndex: 'method', width: 110, render: (value: string) => methodLabel(value) },
];

function TaskSummary({ task }: { task: IpamScanTask }) {
  const meta = taskMeta(task.status);
  const percent = Math.min(100, Math.round(Number(task.progress) || 0));
  return (
    <div className="ipam-task-summary">
      <Space wrap size={6} style={{ marginBottom: 6 }}>
        <Tag color={meta.color}>{meta.label}</Tag>
        <Text>已扫描 {task.scanned ?? 0} / {task.total ?? 0}</Text>
        <Tag color="green">在线 {task.online ?? 0}</Tag>
        <Tag>未响应 {task.idle ?? 0}</Tag>
        {(task.skipped ?? 0) > 0 && <Tag color="orange">跳过 {task.skipped}</Tag>}
        {task.truncated && <Tag color="orange">地址已截断</Tag>}
        {task.finished_at && <Text type="secondary">完成于 {humanTime(task.finished_at)}</Text>}
      </Space>
      <Progress percent={percent} status={task.status === 'failed' ? 'exception' : task.status === 'done' ? 'success' : 'active'} />
      {task.error && <Text type="danger">失败原因：{task.error}</Text>}
    </div>
  );
}

export default function ProbeTab({ api, networks, tasks, activeTask, scanSaving, onStartScan, onRefresh }: ProbeTabProps) {
  const [scanNetworkId, setScanNetworkId] = useState<number | undefined>(undefined);
  const [maxHosts, setMaxHosts] = useState<number | null>(256);
  const [detail, setDetail] = useState<IpamScanTask | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);

  useEffect(() => {
    if (!networks.length) { setScanNetworkId(undefined); return; }
    if (!networks.some((item) => item.id === scanNetworkId)) setScanNetworkId(networks[0].id);
  }, [networks, scanNetworkId]);

  function start() {
    if (!scanNetworkId) { Toast.warning({ content: '请选择要探测的网段' }); return; }
    const max = Math.min(1024, Math.max(1, Math.round(Number(maxHosts) || 256)));
    void onStartScan(scanNetworkId, max);
  }
  async function viewTask(id: number) {
    setDetail({ id, status: 'queued', results: [] } as unknown as IpamScanTask);
    setDetailLoading(true);
    try {
      setDetail(await api(`/api/admin/ipam/scan/tasks/${id}`));
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
      setDetail(null);
    } finally {
      setDetailLoading(false);
    }
  }

  const columns = [
    { title: '任务', dataIndex: 'id', width: 80, render: (value: number) => `#${value}` },
    { title: '网段', dataIndex: 'cidr', width: 150 },
    {
      title: '状态',
      dataIndex: 'status',
      width: 100,
      render: (value: string) => { const meta = taskMeta(value); return <Tag color={meta.color}>{meta.label}</Tag>; },
    },
    {
      title: '进度',
      width: 170,
      render: (_: unknown, row: IpamScanTask) => (
        <div className="ipam-usage">
          <Progress percent={Math.min(100, Math.round(((row.scanned || 0) / Math.max(1, row.total || 1)) * 100))} size="small" showInfo={false} status={row.status === 'failed' ? 'exception' : undefined} />
          <span>{row.scanned ?? 0}/{row.total ?? 0}</span>
        </div>
      ),
    },
    { title: '在线', dataIndex: 'online', width: 70 },
    { title: '未响应', dataIndex: 'idle', width: 80 },
    { title: '跳过', dataIndex: 'skipped', width: 70 },
    { title: '开始时间', dataIndex: 'created_at', width: 165, render: humanTime },
    { title: '完成时间', dataIndex: 'finished_at', width: 165, render: humanTime },
    {
      title: '操作',
      width: 100,
      render: (_: unknown, row: IpamScanTask) => <Button size="small" onClick={() => void viewTask(row.id)}>查看结果</Button>,
    },
  ];

  const activeResults: IpamScanResult[] = Array.isArray(activeTask?.results) ? activeTask!.results : [];

  return (
    <>
      <Card className="inner-card" title="立即探测">
        <Space wrap size={8} align="end">
          <div className="field-stack ipam-inline-field">
            <label htmlFor="ipam-scan-network">探测网段</label>
            <Select
              id="ipam-scan-network"
              value={scanNetworkId}
              onChange={setScanNetworkId}
              options={networks.map((item) => ({ value: item.id, label: `${item.cidr}${item.name ? ` · ${item.name}` : ''}（${item.total} 个地址）` }))}
              placeholder="选择网段"
              style={{ minWidth: 260 }}
            />
          </div>
          <div className="field-stack ipam-inline-field">
            <label htmlFor="ipam-scan-max">最大主机数 <span>1–1024</span></label>
            <InputNumber id="ipam-scan-max" min={1} max={1024} value={maxHosts} onChange={(value) => setMaxHosts(value as number | null)} style={{ width: 140 }} />
          </div>
          <Button type="primary" icon={<ThunderboltOutlined />} loading={scanSaving} disabled={!networks.length} onClick={start}>开始探测</Button>
        </Space>
        <div style={{ marginTop: 6 }}>
          <Text type="secondary">按地址顺序探测前 N 个主机：ARP → Ping → 常用 TCP 端口（22/80/443/445/3389/8080）→ 邻居表获取 MAC。在线且原状态为“可用”的地址会自动改为“已分配”；任务最长运行 150 秒，超时地址记为跳过。</Text>
        </div>
      </Card>
      {activeTask && (
        <Card
          className="inner-card"
          title={`当前探测 · ${activeTask.cidr || `#${activeTask.id}`}`}
          extra={<Text type="secondary">任务 #{activeTask.id}</Text>}
        >
          <TaskSummary task={activeTask} />
          {activeResults.length > 0 && (
            <DataTable
              columns={RESULT_COLUMNS}
              dataSource={activeResults}
              rowKey="address"
              pagination={tablePagination(20)}
              scroll={{ x: 560 }}
              empty="暂无探测结果"
            />
          )}
        </Card>
      )}
      <Card
        className="inner-card"
        title="探测任务记录"
        extra={<Button size="small" onClick={onRefresh}>刷新</Button>}
      >
        <DataTable
          columns={columns}
          dataSource={tasks}
          rowKey="id"
          pagination={tablePagination(20)}
          scroll={{ x: 1220 }}
          empty="暂无探测任务"
        />
      </Card>
      <Modal
        title={detail ? `探测任务 #${detail.id} · ${detail.cidr || ''}` : '探测任务'}
        open={!!detail}
        onCancel={() => setDetail(null)}
        footer={<Button onClick={() => setDetail(null)}>关闭</Button>}
        width="min(920px, calc(100vw - 32px))"
        destroyOnHidden
      >
        {detail && <TaskSummary task={detail} />}
        <DataTable
          loading={detailLoading}
          columns={RESULT_COLUMNS}
          dataSource={Array.isArray(detail?.results) ? detail!.results : []}
          rowKey="address"
          pagination={tablePagination(20)}
          scroll={{ x: 560 }}
          empty="暂无探测结果"
        />
      </Modal>
    </>
  );
}
