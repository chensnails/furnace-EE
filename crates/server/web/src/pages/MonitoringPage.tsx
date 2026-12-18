import { useCallback, useEffect, useMemo, useState } from 'react';
import { HistoryOutlined as IconHistory, WarningOutlined as IconAlertTriangle } from '@ant-design/icons';
import { Button, Card, Input, List, Modal, Space, Tabs, Tag, Typography } from 'antd';
import DataTable from '../components/DataTable';
import Empty from '../components/Empty';
import { Toast } from '../lib/toast';
import PageHeader from '../components/PageHeader';
import { Stat } from '../components/Stat';
import { ALERT_HINTS, eventName, tablePagination } from '../lib/constants';
import { humanTime } from '../lib/format';
import { errorText } from '../lib/api';
import { useMediaQuery } from '../hooks/useMediaQuery';

export default function MonitoringPage({ api, onRefresh, onOpenDevice, alerts, events }: any) {
  const [view, setView] = useState('all');
  const [history, setHistory] = useState<any[]>([]);
  const [historyError, setHistoryError] = useState('');
  const [historyLoading, setHistoryLoading] = useState(false);
  const [ackTarget, setAckTarget] = useState<any>(null);
  const [ackNote, setAckNote] = useState('');
  const [ackLoading, setAckLoading] = useState(false);
  const loadHistory = useCallback(async () => {
    setHistoryLoading(true);
    try { const data = await api('/api/admin/alert-history'); setHistory(data.items || []); setHistoryError(''); }
    catch (error) { setHistoryError(errorText(error)); }
    finally { setHistoryLoading(false); }
  }, [api]);
  useEffect(() => { if (view === 'history') void loadHistory(); }, [loadHistory, view]);
  const isMobile = useMediaQuery('(max-width: 768px)');
  const rows = useMemo(() => [
    ...(view !== 'events' ? alerts.filter((row) => view === 'all' || (view === 'alerts' ? row.status !== 'acknowledged' : row.status === 'acknowledged')).map((row) => ({ ...row, monitorType: 'alert' })) : []),
    ...(['all', 'events'].includes(view) ? events.map((row) => ({ ...row, monitorType: 'event' })) : []),
  ].sort((left, right) => new Date(right.occurred_at || right.updated_at || 0).getTime() - new Date(left.occurred_at || left.updated_at || 0).getTime()), [alerts, events, view]);

  async function acknowledge() {
    if (!ackTarget) return;
    setAckLoading(true);
    try {
      await api(`/api/admin/alerts/${encodeURIComponent(ackTarget.client_id)}/${encodeURIComponent(ackTarget.kind)}/ack`, { method: 'POST', json: { note: ackNote } });
      Toast.success({ content: '告警已确认' });
      setAckTarget(null);
      setAckNote('');
      await onRefresh();
    } catch (error) { Toast.error({ content: errorText(error) }); }
    finally { setAckLoading(false); }
  }

  const columns = [
    { title: '类别', dataIndex: 'monitorType', render: (value) => <Tag color={value === 'alert' ? 'orange' : 'blue'}>{value === 'alert' ? '待处理告警' : '事件'}</Tag> },
    { title: '动态', dataIndex: 'kind', render: (value) => eventName(value) },
    { title: '设备', dataIndex: 'name', render: (value) => <b>{value || '—'}</b> },
    { title: '说明', dataIndex: 'message', render: (value, row) => value || row.description || ALERT_HINTS[row.kind] || '—' },
    { title: '时间', render: (_, row) => humanTime(row.occurred_at || row.updated_at) },
    {
      title: '操作',
      render: (_, row) => (
        <Space>
          {row.monitorType === 'alert' && row.status !== 'acknowledged' && <Button size="small" onClick={() => { setAckTarget(row); setAckNote(''); }}>确认</Button>}
          {onOpenDevice && <Button size="small" type="text" disabled={!row.client_id} onClick={() => onOpenDevice(row.client_id)}>查看设备</Button>}
        </Space>
      ),
    },
  ];

  return (
    <>
      <PageHeader overline="MONITORING" title="告警" description="查看待处理风险、状态变化和恢复记录。" />
      <div className="stat-grid monitoring-summary">
        <Stat label="待处理告警" value={alerts.filter((row) => row.status !== 'acknowledged').length} tone={alerts.some((row) => row.status !== 'acknowledged') ? 'orange' : 'green'} icon={<IconAlertTriangle />} onClick={() => setView(view === 'alerts' ? 'all' : 'alerts')} selected={view === 'alerts'} actionLabel="筛选待处理告警" />
        <Stat label="近期事件" value={events.length} tone="blue" icon={<IconHistory />} onClick={() => setView(view === 'events' ? 'all' : 'events')} selected={view === 'events'} actionLabel="筛选事件记录" />
      </div>
      <Card className="data-card">
        <div className="card-toolbar">
          <Tabs
            type="line"
            size="small"
            activeKey={view}
            onChange={setView}
            items={[
              { key: 'all', label: `全部动态 · ${alerts.length + events.length}` },
              { key: 'alerts', label: `待处理告警 · ${alerts.filter((row) => row.status !== 'acknowledged').length}` },
              { key: 'acknowledged', label: `已确认 · ${alerts.filter((row) => row.status === 'acknowledged').length}` },
              { key: 'history', label: '告警历史' },
              { key: 'events', label: `事件记录 · ${events.length}` },
            ]}
          />
        </div>
        {view === 'history' ? <><div className="card-toolbar"><Typography.Text type="secondary">最近 500 条告警周期；上线前已恢复的历史数据无法补建。</Typography.Text><Button size="small" onClick={() => void loadHistory()} loading={historyLoading}>刷新</Button></div>{historyError && <Typography.Text type="danger">读取失败：{historyError}</Typography.Text>}<DataTable loading={historyLoading} dataSource={history} rowKey="id" pagination={tablePagination(20)} empty={<Empty title="暂无告警历史" />} columns={[{title:'设备',dataIndex:'name'},{title:'告警',dataIndex:'kind',render:eventName},{title:'状态',render:(_,row)=>row.recovered_at?<Tag color="green">已恢复</Tag>:row.acknowledged_at?<Tag color="blue">已确认</Tag>:<Tag color="orange">待处理</Tag>},{title:'发生时间',dataIndex:'started_at',render:humanTime},{title:'恢复时间',dataIndex:'recovered_at',render:(v)=>v?humanTime(v):'—'},{title:'确认人',dataIndex:'acknowledged_by',render:(v)=>v||'—'},{title:'确认时间',dataIndex:'acknowledged_at',render:(v)=>v?humanTime(v):'—'},{title:'备注',dataIndex:'note',render:(v)=>v||'—'}]} /></> : isMobile ? <List key={view} dataSource={rows} locale={{ emptyText: <Empty title={view === 'alerts' ? '当前没有待处理告警' : view === 'events' ? '暂无事件记录' : '暂无告警或事件'} /> }} pagination={{ defaultPageSize: 20, showSizeChanger: true, pageSizeOptions: [10, 20, 50, 100], size: 'small', showLessItems: true }} renderItem={(row: any) => <List.Item><Card size="small" style={{ width: '100%' }} title={<Space wrap><Tag color={row.monitorType === 'alert' ? 'orange' : 'blue'}>{row.monitorType === 'alert' ? (row.status === 'acknowledged' ? '已确认' : '待处理告警') : '事件'}</Tag>{eventName(row.kind)}</Space>}><Space orientation="vertical" size={4} style={{ width: '100%' }}><Typography.Text strong style={{ overflowWrap: 'anywhere' }}>{row.name || '—'}</Typography.Text><Typography.Text>{row.message || row.description || ALERT_HINTS[row.kind] || '—'}</Typography.Text><Typography.Text type="secondary">{humanTime(row.occurred_at || row.updated_at)}</Typography.Text><Space wrap>{row.monitorType === 'alert' && row.status !== 'acknowledged' && <Button size="small" onClick={() => { setAckTarget(row); setAckNote(''); }}>确认</Button>}{onOpenDevice && <Button size="small" disabled={!row.client_id} onClick={() => onOpenDevice(row.client_id)}>查看设备</Button>}</Space></Space></Card></List.Item>} /> : <DataTable
          columns={columns}
          dataSource={rows}
          rowKey={(row, index) => `${row.monitorType}-${row.client_id || ''}-${row.kind || ''}-${row.occurred_at || row.updated_at || index}`}
          pagination={tablePagination(20, view)}
          empty={<Empty title={view === 'alerts' ? '当前没有待处理告警' : view === 'events' ? '暂无事件记录' : '暂无告警或事件'} />}
        />}
      </Card>
      <Modal title="确认告警" open={!!ackTarget} onCancel={() => setAckTarget(null)} onOk={() => void acknowledge()} confirmLoading={ackLoading} okText="确认告警" cancelText="取消">
        <Typography.Paragraph>确认后告警会从待处理列表移至已确认；如仍未恢复，仍可在告警历史中追踪。</Typography.Paragraph>
        <Input.TextArea value={ackNote} onChange={(event) => setAckNote(event.target.value)} maxLength={500} showCount placeholder="处理备注（可选）" autoSize={{ minRows: 2, maxRows: 4 }} />
      </Modal>
    </>
  );
}
