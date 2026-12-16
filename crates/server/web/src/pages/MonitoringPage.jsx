import React, { useMemo, useState } from 'react';
import { HistoryOutlined as IconHistory, WarningOutlined as IconAlertTriangle } from '@ant-design/icons';
import { Button, Card, Space, Tabs, Tag } from 'antd';
import DataTable from '../components/DataTable';
import Empty from '../components/Empty';
import { Toast } from '../lib/toast';
import PageHeader from '../components/PageHeader';
import { Stat } from '../components/Stat';
import { ALERT_HINTS, eventName, tablePagination } from '../lib/constants';
import { humanTime } from '../lib/format';
import { errorText } from '../lib/api';

export default function MonitoringPage({ api, onRefresh, onOpenDevice, alerts, events }) {
  const [view, setView] = useState('all');
  const rows = useMemo(() => [
    ...(view !== 'events' ? alerts.map((row) => ({ ...row, monitorType: 'alert' })) : []),
    ...(view !== 'alerts' ? events.map((row) => ({ ...row, monitorType: 'event' })) : []),
  ].sort((left, right) => new Date(right.occurred_at || right.updated_at || 0) - new Date(left.occurred_at || left.updated_at || 0)), [alerts, events, view]);

  async function acknowledge(row) {
    try {
      await api(`/api/admin/alerts/${encodeURIComponent(row.client_id)}/${encodeURIComponent(row.kind)}/ack`, { method: 'POST', json: { note: '' } });
      Toast.success({ content: '告警已确认' });
      await onRefresh();
    } catch (error) { Toast.error({ content: errorText(error) }); }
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
          {row.monitorType === 'alert' && <Button size="small" onClick={() => void acknowledge(row)}>确认</Button>}
          {onOpenDevice && <Button size="small" type="text" disabled={!row.client_id} onClick={() => onOpenDevice(row.client_id)}>查看设备</Button>}
        </Space>
      ),
    },
  ];

  return (
    <>
      <PageHeader overline="MONITORING" title="告警" description="查看待处理风险、状态变化和恢复记录。" />
      <div className="stat-grid monitoring-summary">
        <Stat label="待处理告警" value={alerts.length} tone={alerts.length ? 'orange' : 'green'} icon={<IconAlertTriangle />} />
        <Stat label="近期事件" value={events.length} tone="blue" icon={<IconHistory />} />
      </div>
      <Card className="data-card">
        <div className="card-toolbar">
          <Tabs
            type="button"
            size="small"
            activeKey={view}
            onChange={setView}
            items={[
              { key: 'all', label: `全部动态 · ${alerts.length + events.length}` },
              { key: 'alerts', label: `待处理告警 · ${alerts.length}` },
              { key: 'events', label: `事件记录 · ${events.length}` },
            ]}
          />
        </div>
        <DataTable
          columns={columns}
          dataSource={rows}
          rowKey={(row, index) => `${row.monitorType}-${row.client_id || ''}-${row.kind || ''}-${row.occurred_at || row.updated_at || index}`}
          pagination={tablePagination(20, view)}
          empty={<Empty title={view === 'alerts' ? '当前没有待处理告警' : view === 'events' ? '暂无事件记录' : '暂无告警或事件'} />}
        />
      </Card>
    </>
  );
}
