import React from 'react';
import { useEffect, useMemo, useState } from 'react';
import { SearchOutlined as IconSearch } from '@ant-design/icons';
import { Button, Card, Checkbox, Input, List, Modal, Select, Space, Tag, Typography } from 'antd';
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
import { useMediaQuery } from '../../hooks/useMediaQuery';

const { Text } = Typography;

const TASK_ACTIONS = [
  ['collect', '立即采集'], ['network_test', '网络检测'], ['diagnostics', '诊断信息'],
  ['service_status', '服务状态'], ['update', '检查更新'], ['restart', '重启服务'],
];

export default function TasksTab({ api, devices }: any) {
  const isMobile = useMediaQuery('(max-width: 768px)');
  const resource = useResource((signal) => api('/api/admin/tasks', { signal }), [api]);
  const tasks = (resource.data as any)?.tasks || [];
  const [selected, setSelected] = useState<any[]>([]);
  const [probeQuery, setProbeQuery] = useState('');
  const [probeStatus, setProbeStatus] = useState('all');
  const [saving, setSaving] = useState(false);
  const [taskDetail, setTaskDetail] = useState<any>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  async function showTask(id: number) {
    setTaskDetail({ id, targets: [] });
    setDetailLoading(true);
    try { const data = await api(`/api/admin/tasks/${id}/targets`); setTaskDetail({ id, targets: data.targets || [] }); }
    catch (error) { setTaskDetail(null); Toast.error({ content: errorText(error) }); }
    finally { setDetailLoading(false); }
  }
  const detailHasPending = (taskDetail?.targets || []).some((target: any) => ['queued', 'issued'].includes(target.status));
  useEffect(() => {
    if (!taskDetail?.id || !detailHasPending) return undefined;
    let active = true;
    const timer = window.setInterval(async () => {
      try {
        const data = await api(`/api/admin/tasks/${taskDetail.id}/targets`);
        if (active) setTaskDetail((previous: any) => previous?.id === taskDetail.id ? { ...previous, targets: data.targets || [] } : previous);
      } catch { /* 手动刷新或下次轮询仍可重试，避免后台弹出重复提示 */ }
    }, 5000);
    return () => { active = false; window.clearInterval(timer); };
  }, [api, taskDetail?.id, detailHasPending]);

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

  function selectWithinLimit(next: string[]) {
    const unique = [...new Set(next)];
    if (unique.length > 500) Toast.warning({ content: '单个任务最多选择 500 台探针，请分批创建任务' });
    setSelected(unique.slice(0, 500));
  }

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

  async function retryFailed(task: any) {
    try {
      const result = await api(`/api/admin/tasks/${task.id}/retry-failed`, { method: 'POST' });
      Toast.success({ content: `已创建失败项重试任务 #${result.id}，共 ${result.targets} 台` });
      setTaskDetail(null);
      resource.reload();
    } catch (error) { Toast.error({ content: errorText(error) }); }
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
          <Tag color={selected.length ? 'blue' : 'default'}>已选 {selected.length} / 500 台</Tag>
        </div>
        <div className="task-actions">
          {TASK_ACTIONS.map(([kind, label]) => (
            <Button key={kind} type={kind === 'collect' ? 'primary' : 'default'} loading={saving} disabled={!selected.length} onClick={() => void createTask(kind)}>{label}</Button>
          ))}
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
                <Button size="small" onClick={() => selectWithinLimit([...selected, ...filteredProbes.map((device) => device.client_id)])}>选择筛选结果</Button>
                <Button size="small" onClick={() => selectWithinLimit(probes.filter(isOnline).map((device) => device.client_id))}>仅选在线</Button>
                <Button size="small" onClick={() => setSelected([])}>清空</Button>
              </Space>
            </div>
            {isMobile ? <List key={`${probeQuery}:${probeStatus}`} dataSource={filteredProbes} loading={resource.loading} pagination={{ defaultPageSize: 20, showSizeChanger: true, pageSizeOptions: [10, 20, 50, 100], size: 'small', showLessItems: true }} renderItem={(device: any) => <List.Item><Card size="small" style={{ width: '100%' }}><Space orientation="vertical" size={4} style={{ width: '100%' }}><Checkbox checked={selected.includes(device.client_id)} disabled={selected.length >= 500 && !selected.includes(device.client_id)} onChange={(event) => selectWithinLimit(event.target.checked ? [...selected, device.client_id] : selected.filter((id) => id !== device.client_id))}>{device.note || device.hostname || device.client_id}</Checkbox><Text type="secondary" style={{ overflowWrap: 'anywhere' }}>{device.hostname && device.note ? device.hostname : device.client_id}</Text><Text>{device.os_name || '—'} · <Tag color={isOnline(device) ? 'green' : 'default'}>{isOnline(device) ? '在线' : '离线'}</Tag></Text><Text type="secondary">最近上报：{humanTime(device.last_seen)}</Text></Space></Card></List.Item>} /> : <DataTable
              className="ops-device-table"
              dataSource={filteredProbes}
              rowKey="client_id"
              loading={resource.loading}
              rowSelection={{ selectedRowKeys: selected, onChange: (keys) => selectWithinLimit(keys as string[]), preserveSelectedRowKeys: true, getCheckboxProps: (device) => ({ disabled: selected.length >= 500 && !selected.includes(device.client_id) }) }}
              pagination={tablePagination(20)}
              columns={[
                { title: '探针', render: (_, device) => <div className="device-row"><i className={`state-dot ${isOnline(device) ? 'online' : ''}`} /><span className="ops-device-name">{device.note || device.hostname || device.client_id}<small>{device.hostname && device.note ? device.hostname : device.client_id}</small></span></div> },
                { title: '系统', dataIndex: 'os_name', render: (value) => value || '—' },
                { title: '最近上报', dataIndex: 'last_seen', render: humanTime },
                { title: '状态', render: (_, device) => <Tag color={isOnline(device) ? 'green' : 'default'}>{isOnline(device) ? '在线' : '离线'}</Tag> },
              ]}
            />}
          </>
        ) : <Empty title="暂无可操作的 agnet" description="只有安装了 agnet 的设备会出现在批量任务中。" />}
      </Card>
      <RecordsTable
        title="最近任务"
        columns={[
          { title: '任务', render: (_, row) => `#${row.id} · ${taskKindLabel(row.kind)}` },
          { title: '状态', dataIndex: 'status', render: (value) => <Tag color={statusTone(value)}>{taskStatusLabel(value)}</Tag> },
          { title: '完成情况', render: (_, row) => <Space wrap><Tag color="green">完成 {row.done || 0}</Tag>{row.failed > 0 && <Tag color="red">失败 {row.failed}</Tag>}{row.pending > 0 && <Tag color="blue">待执行 {row.pending}</Tag>}<Text type="secondary">共 {row.targets || 0} 台</Text></Space> },
          { title: '时间', dataIndex: 'requested_at', render: humanTime },
          { title: '详情', dataIndex: 'detail', render: (value) => value || '—' },
          { title: '操作', render: (_, row) => <Button size="small" onClick={() => void showTask(row.id)}>查看结果</Button> },
        ]}
        records={tasks}
        empty="暂无任务记录"
      />
      <Modal title={`任务结果 · #${taskDetail?.id || ''}`} open={!!taskDetail} onCancel={() => setTaskDetail(null)} footer={null} width="min(900px, calc(100vw - 32px))">
        <Space wrap style={{ marginBottom: 12 }}><Tag color="green">完成 {(taskDetail?.targets || []).filter((target: any) => target.status === 'done').length}</Tag><Tag color="red">失败 {(taskDetail?.targets || []).filter((target: any) => target.status === 'failed').length}</Tag><Tag color="blue">待处理 {(taskDetail?.targets || []).filter((target: any) => ['queued', 'issued'].includes(target.status)).length}</Tag><Button size="small" onClick={() => taskDetail?.id && void showTask(taskDetail.id)} loading={detailLoading}>刷新结果</Button><Button size="small" danger disabled={!(taskDetail?.targets || []).some((target: any) => target.status === 'failed')} onClick={() => Modal.confirm({ title: '重试失败设备', content: '将为失败设备创建一个新的批量任务并再次执行原操作。已成功和仍在执行的设备不会被重试。', okText: '确认重试', cancelText: '取消', onOk: () => retryFailed(taskDetail) })}>重试失败项</Button></Space>
        <DataTable loading={detailLoading} rowKey="client_id" dataSource={taskDetail?.targets || []} pagination={tablePagination(20)} columns={[{ title: '设备', dataIndex: 'name' }, { title: '状态', dataIndex: 'status', render: (value) => <Tag color={statusTone(value)}>{taskStatusLabel(value)}</Tag> }, { title: '结果', dataIndex: 'result', render: (value) => value || '—' }, { title: '更新时间', dataIndex: 'updated_at', render: humanTime }]} />
      </Modal>
    </>
  );
}
