import { useCallback, useEffect, useMemo, useState } from 'react';
import { ReloadOutlined as IconRefresh } from '@ant-design/icons';
import { Button, Card, Modal, Select, Space, Tabs, Tag, Typography } from 'antd';
import DataTable from '../components/DataTable';
import { Toast } from '../lib/toast';
import PageHeader from '../components/PageHeader';
import { RecordsTable } from '../components/RecordsTable';
import { ErrorState } from '../components/StateViews';
import { tablePagination } from '../lib/constants';
import { errorText } from '../lib/api';
import { humanTime } from '../lib/format';

const { Text } = Typography;

function confirmAction(options) {
  Modal.confirm({ ...options, okButtonProps: { ...(options.okButtonProps || {}), danger: true } });
}

export default function IdentityPage({ api, devices, refresh }: any) {
  const [candidates, setCandidates] = useState<any[]>([]);
  const [distinct, setDistinct] = useState<any[]>([]);
  const [merges, setMerges] = useState<any[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState('');
  const [section, setSection] = useState('candidates');
  const [mergeTargets, setMergeTargets] = useState({});
  const names = useMemo(() => new Map(devices.map((device) => [device.client_id, device.note || device.hostname || device.client_id])), [devices]);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [candidateData, distinctData, mergeData] = await Promise.all([
        api('/api/admin/identity/candidates'), api('/api/admin/identity/distinct'), api('/api/admin/identity/merges'),
      ]);
      setCandidates(candidateData.candidates || []);
      setDistinct(distinctData.decisions || []);
      setMerges(mergeData.merges || []);
      setLoadError('');
    } catch (error) {
      setLoadError(errorText(error));
    } finally {
      setLoading(false);
    }
  }, [api]);
  useEffect(() => { void load(); }, [load]);

  async function decide(path, body) {
    try {
      await api(path, { method: 'POST', json: body });
      Toast.success({ content: '身份记录已更新' });
      await Promise.all([load(), refresh()]);
    } catch (error) { Toast.error({ content: errorText(error) }); }
  }

  const candidateColumns = [
    { title: '设备 A', dataIndex: 'left_id', render: (value) => <span>{names.get(value) || value}<small className="table-id">{value}</small></span> },
    { title: '设备 B', dataIndex: 'right_id', render: (value) => <span>{names.get(value) || value}<small className="table-id">{value}</small></span> },
    { title: '匹配依据', dataIndex: 'matched', render: (value) => (value || []).map((item) => <Tag key={item}>{item}</Tag>) },
    { title: '冲突', dataIndex: 'conflicts', render: (value) => (value || []).map((item) => <Tag color="orange" key={item}>{item}</Tag>) },
    {
      title: '处理',
      render: (_, row) => (
        <Space wrap>
          <Button size="small" onClick={() => void decide('/api/admin/identity/distinct', { left_id: row.left_id, right_id: row.right_id })}>判为不同</Button>
          <Select
            className="merge-target"
            aria-label={`合并保留目标（${names.get(row.left_id) || row.left_id} / ${names.get(row.right_id) || row.right_id}）`}
            value={mergeTargets[row.left_id] || row.right_id}
            onChange={(value) => setMergeTargets((previous) => ({ ...previous, [row.left_id]: value }))}
            options={[{ value: row.left_id, label: `保留 ${names.get(row.left_id) || row.left_id}` }, { value: row.right_id, label: `保留 ${names.get(row.right_id) || row.right_id}` }]}
          />
          <Button
            size="small"
            type="primary"
            onClick={() => {
              const targetId = mergeTargets[row.left_id] || row.right_id;
              const sourceId = targetId === row.left_id ? row.right_id : row.left_id;
              confirmAction({
                title: '合并设备历史',
                content: `将“${names.get(sourceId) || sourceId}”的快照和历史并入“${names.get(targetId) || targetId}”，此操作可撤销。`,
                onOk: () => decide('/api/admin/identity/merges', { source_id: sourceId, target_id: targetId }),
              });
            }}
          >合并</Button>
        </Space>
      ),
    },
  ];

  const distinctColumns = [
    { title: '设备 A', dataIndex: 'left_name', render: (value, row) => value || names.get(row.left_id) || row.left_id },
    { title: '设备 B', dataIndex: 'right_name', render: (value, row) => value || names.get(row.right_id) || row.right_id },
    { title: '时间', dataIndex: 'created_at', render: humanTime },
    { title: '操作', render: (_, row) => <Button size="small" onClick={async () => { try { await api(`/api/admin/identity/distinct/${row.id}`, { method: 'DELETE' }); await load(); } catch (error) { Toast.error({ content: errorText(error) }); } }}>撤销判定</Button> },
  ];

  const mergeColumns = [
    { title: '来源设备', dataIndex: 'source_name', render: (value, row) => value || row.source_id },
    { title: '目标设备', dataIndex: 'target_name', render: (value, row) => value || row.target_id },
    { title: '时间', dataIndex: 'created_at', render: humanTime },
    {
      title: '操作',
      render: (_, row) => (
        <Button size="small" onClick={() => confirmAction({
          title: '撤销设备合并',
          content: `确定撤销“${row.source_name || row.source_id}”与“${row.target_name || row.target_id}”的合并吗？来源设备及其历史将重新分离。`,
          okText: '撤销合并',
          cancelText: '取消',
          onOk: async () => {
            try {
              await api(`/api/admin/identity/merges/${row.id}/undo`, { method: 'POST' });
              await Promise.all([load(), refresh()]);
              Toast.success({ content: '已撤销设备合并' });
            } catch (error) { Toast.error({ content: errorText(error) }); throw error; }
          },
        })}>撤销合并</Button>
      ),
    },
  ];

  return (
    <>
      <PageHeader overline="DEVICE IDENTITY" title="身份整理" description="复核疑似重复设备；可以合并，也可判定为独立设备。" extra={<Button icon={<IconRefresh />} onClick={() => void load()} loading={loading}>重新扫描</Button>} />
      {loadError && <ErrorState message={loadError} onRetry={() => void load()} />}
      <Card className="identity-workspace">
        <Tabs
          className="identity-tabs"
          aria-label="身份整理分区"
          type="line"
          size="small"
          activeKey={section}
          onChange={setSection}
          items={[
            { key: 'candidates', label: `待复核 · ${candidates.length}` },
            { key: 'distinct', label: `已判不同 · ${distinct.length}` },
            { key: 'merges', label: `已合并 · ${merges.length}` },
          ]}
        />
        {section === 'candidates' && (
          <>
            <Text type="secondary" className="identity-help">设备编号、硬件序列号和有效网卡信息用于辅助判断。确认是同一台设备时选择保留项并合并；确认不同则记录为独立设备。</Text>
            {candidates.length ? (
              <Card className="inner-card">
                <div className="card-toolbar"><strong className="card-title">疑似重复设备</strong></div>
                <DataTable columns={candidateColumns} dataSource={candidates.map((item, index) => ({ ...item, id: `${item.left_id}-${item.right_id}-${index}` }))} rowKey="id" pagination={tablePagination()} />
              </Card>
            ) : <RecordsTable title="疑似重复设备" columns={candidateColumns} records={[]} empty="没有待复核的设备对" />}
          </>
        )}
        {section === 'distinct' && <RecordsTable title="判定为不同设备" columns={distinctColumns} records={distinct} empty="暂无独立设备判定" />}
        {section === 'merges' && <RecordsTable title="已合并设备" columns={mergeColumns} records={merges} empty="暂无合并记录" />}
      </Card>
    </>
  );
}
