import React, { useMemo, useState } from 'react';
import { SearchOutlined as IconSearch } from '@ant-design/icons';
import { Button, Card, Input, Select, Space, Tag, Typography } from 'antd';
import DataTable from '../../components/DataTable';
import Empty from '../../components/Empty';
import SectionTitle from '../../components/SectionTitle';
import { Toast } from '../../lib/toast';
import { RecordsTable } from '../../components/RecordsTable';
import { ErrorState } from '../../components/StateViews';
import { isOnline } from '../../lib/device';
import { taskKindLabel, taskStatusLabel, statusTone, tablePagination } from '../../lib/constants';
import { humanTime } from '../../lib/format';
import { errorText } from '../../lib/api';
import { useResource } from '../../hooks/useResource';

const { Text } = Typography;

const TASK_ACTIONS = [
  ['collect', '立即采集'], ['network_test', '网络检测'], ['diagnostics', '诊断信息'],
  ['service_status', '服务状态'], ['update', '检查更新'], ['restart', '重启服务'],
];

export default function TasksTab({ api, devices }) {
  const resource = useResource((signal) => api('/api/admin/tasks', { signal }), [api]);
  const tasks = resource.data?.tasks || [];
  const [selected, setSelected] = useState([]);
  const [probeQuery, setProbeQuery] = useState('');
  const [probeStatus, setProbeStatus] = useState('all');
  const [saving, setSaving] = useState(false);

  const probes = useMemo(() => devices.filter((device) => device.client_kind === 'probe'), [devices]);
  const filteredProbes = useMemo(() => {
    const keyword = probeQuery.trim().toLocaleLowerCase();
    return probes.filter((device) => {
      if (probeStatus === 'online' && !isOnline(device)) return false;
      if (probeStatus === 'offline' && isOnline(device)) return false;
      return !keyword || [device.note, device.hostname, device.client_id, device.os_name].some((value) => String(value || '').toLocaleLowerCase().includes(keyword));
    });
  }, [probes, probeQuery, probeStatus]);
  React.useEffect(() => { setSelected((previous) => previous.filter((id) => probes.some((device) => device.client_id === id))); }, [probes]);

  async function createTask(kind) {
    setSaving(true);
    try {
      await api('/api/admin/tasks', { method: 'POST', json: { kind, client_ids: selected } });
      Toast.success({ content: '任务已创建，agnet 下次轮询时执行' });
      resource.reload();
    } catch (error) {
      Toast.error({ content: errorText(error) });
    } finally {
      setSaving(false);
    }
  }

  return (
    <>
      {resource.error && <ErrorState message={resource.error} onRetry={resource.reload} />}
      <Card className="inner-card">
        <div className="card-toolbar">
          <div>
            <SectionTitle>创建批量任务</SectionTitle>
            <Text type="secondary">通过筛选和分页选择探针；已选择的设备会跨页保留，任务在 agnet 下次轮询时执行。</Text>
          </div>
          <Tag color={selected.length ? 'blue' : 'default'}>已选 {selected.length} 台</Tag>
        </div>
        {probes.length ? (
          <>
            <div className="ops-selection-toolbar">
              <Input value={probeQuery} onChange={(event) => setProbeQuery(event.target.value)} prefix={<IconSearch />} allowClear placeholder="搜索设备名称、编号或系统" aria-label="搜索探针" />
              <Select
                value={probeStatus}
                onChange={setProbeStatus}
                aria-label="按在线状态筛选探针"
                options={[
                  { value: 'all', label: `全部探针 · ${probes.length}` },
                  { value: 'online', label: `仅在线 · ${probes.filter(isOnline).length}` },
                  { value: 'offline', label: `仅离线 · ${probes.filter((device) => !isOnline(device)).length}` },
                ]}
              />
              <Space wrap>
                <Button size="small" onClick={() => setSelected((previous) => [...new Set([...previous, ...filteredProbes.map((device) => device.client_id)])])}>选择筛选结果</Button>
                <Button size="small" onClick={() => setSelected(probes.filter(isOnline).map((device) => device.client_id))}>仅选在线</Button>
                <Button size="small" onClick={() => setSelected([])}>清空</Button>
              </Space>
            </div>
            <DataTable
              className="ops-device-table"
              dataSource={filteredProbes}
              rowKey="client_id"
              loading={resource.loading}
              rowSelection={{ selectedRowKeys: selected, onChange: (keys) => setSelected(keys), preserveSelectedRowKeys: true }}
              pagination={tablePagination(20)}
              columns={[
                { title: '探针', render: (_, device) => <div className="device-row"><i className={`state-dot ${isOnline(device) ? 'online' : ''}`} /><span className="ops-device-name">{device.note || device.hostname || device.client_id}<small>{device.hostname && device.note ? device.hostname : device.client_id}</small></span></div> },
                { title: '系统', dataIndex: 'os_name', render: (value) => value || '—' },
                { title: '最近上报', dataIndex: 'last_seen', render: humanTime },
                { title: '状态', render: (_, device) => <Tag color={isOnline(device) ? 'green' : 'default'}>{isOnline(device) ? '在线' : '离线'}</Tag> },
              ]}
            />
          </>
        ) : <Empty title="暂无可操作的 agnet" description="只有安装了 agnet 的设备会出现在批量任务中。" />}
        <div className="task-actions">
          {TASK_ACTIONS.map(([kind, label]) => (
            <Button key={kind} type={kind === 'collect' ? 'primary' : 'default'} loading={saving} disabled={!selected.length} onClick={() => void createTask(kind)}>{label}</Button>
          ))}
        </div>
      </Card>
      <RecordsTable
        title="最近任务"
        columns={[
          { title: '任务', render: (_, row) => `#${row.id} · ${taskKindLabel(row.kind)}` },
          { title: '状态', dataIndex: 'status', render: (value) => <Tag color={statusTone(value)}>{taskStatusLabel(value)}</Tag> },
          { title: '完成情况', render: (_, row) => `${row.done || 0} / ${row.targets || 0}` },
          { title: '时间', dataIndex: 'requested_at', render: humanTime },
          { title: '详情', dataIndex: 'detail', render: (value) => value || '—' },
        ]}
        records={tasks}
        empty="暂无任务记录"
      />
    </>
  );
}
