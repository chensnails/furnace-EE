import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert, Button, Card, Input, Modal, Select, Space, Tag, Typography } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime, relativeTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import { usePolling } from '../../hooks/usePolling';
import {
  ALERT_SEVERITY_OPTIONS,
  ALERT_STATUS_OPTIONS,
  alertSummary,
  severityMeta,
  type NmsAlert,
} from '../../lib/nms';

const { Text } = Typography;

interface AlertsTabProps {
  api: any;
  refreshKey?: number;
  onChanged: () => void;
  onOpenDevice?: (id: number) => void;
  deviceId?: number | null;
}

/** 网络告警中心：展示 LibreNMS 告警快照，并支持本地确认（不关闭 LibreNMS 告警）。 */
export default function AlertsTab({ api, refreshKey = 0, onChanged, onOpenDevice, deviceId = null }: AlertsTabProps) {
  const [status, setStatus] = useState('active');
  const [severity, setSeverity] = useState('all');
  const [items, setItems] = useState<NmsAlert[]>([]);
  const [activeCount, setActiveCount] = useState(0);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [ackTarget, setAckTarget] = useState<NmsAlert | null>(null);
  const [ackNote, setAckNote] = useState('');
  const [acking, setAcking] = useState(false);
  const filtersRef = useRef({ status, severity });
  filtersRef.current = { status, severity };

  const fetchAlerts = useCallback(async (silent: boolean, signal?: AbortSignal) => {
    const current = filtersRef.current;
    const query = new URLSearchParams();
    query.set('status', current.status);
    if (current.severity !== 'all') query.set('severity', current.severity);
    if (deviceId) query.set('device_id', String(deviceId));
    try {
      const data = await api(`/api/admin/nms/alerts?${query}`, signal ? { signal } : undefined);
      setItems(Array.isArray(data?.items) ? data.items : []);
      setActiveCount(Number(data?.active || 0));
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
  }, [api, deviceId]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    void fetchAlerts(false, controller.signal);
    return () => controller.abort();
  }, [fetchAlerts, refreshKey, status, severity]);

  usePolling(() => fetchAlerts(true), { intervalMs: 30_000 });

  async function submitAck() {
    if (!ackTarget) return;
    setAcking(true);
    try {
      await api(`/api/admin/nms/alerts/${ackTarget.id}/ack`, { method: 'POST', json: { note: ackNote.trim() } });
      Toast.success({ content: `已本地确认告警 #${ackTarget.id}` });
      setAckTarget(null);
      setAckNote('');
      onChanged();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setAcking(false);
    }
  }

  const columns: any[] = [];
  if (!deviceId) {
    columns.push({
      title: '设备',
      width: 180,
      render: (_: unknown, row: NmsAlert) => (
        <div>
          {onOpenDevice
            ? <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.device_id)}>{row.device_name || `设备 #${row.device_id}`}</Button>
            : <b>{row.device_name || `设备 #${row.device_id}`}</b>}
          <div><Text type="secondary">{row.device_ip}</Text></div>
        </div>
      ),
    });
  }
  columns.push(
    {
      title: '规则',
      width: 170,
      render: (_: unknown, row: NmsAlert) => row.rule_name || <Text type="secondary">—</Text>,
    },
    {
      title: '级别',
      width: 80,
      render: (_: unknown, row: NmsAlert) => {
        const meta = severityMeta(row.severity);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: '状态',
      width: 96,
      render: (_: unknown, row: NmsAlert) => {
        if (!row.active) return <Tag>已恢复</Tag>;
        if (row.ack_at) return <Tag color="blue" title={`确认时间 ${humanTime(row.ack_at)}${row.ack_by ? ` · ${row.ack_by}` : ''}`}>已确认</Tag>;
        return <Tag color="red">活动</Tag>;
      },
    },
    {
      title: '告警内容',
      render: (_: unknown, row: NmsAlert) => (
        <div>
          <span className="nms-alert-detail" title={alertSummary(row)}>{alertSummary(row)}</span>
          {row.ack_note && <div><Text type="secondary">确认备注：{row.ack_note}</Text></div>}
        </div>
      ),
    },
    {
      title: '发生时间',
      width: 170,
      render: (_: unknown, row: NmsAlert) => <span title={humanTime(row.timestamp)}>{relativeTime(row.timestamp)}</span>,
    },
    {
      title: '操作',
      width: 110,
      render: (_: unknown, row: NmsAlert) => {
        if (row.active && !row.ack_at) {
          return <Button size="small" type="primary" onClick={() => { setAckTarget(row); setAckNote(''); }}>确认</Button>;
        }
        if (row.active && row.ack_at) {
          return <Text type="secondary">已确认{row.ack_by ? ` · ${row.ack_by}` : ''}</Text>;
        }
        return <Text type="secondary">—</Text>;
      },
    },
  );

  return (
    <Card className="inner-card">
      <div className="nms-toolbar">
        <Space wrap size={8}>
          <Select value={status} options={ALERT_STATUS_OPTIONS} onChange={setStatus} aria-label="按告警状态筛选" />
          <Select value={severity} options={ALERT_SEVERITY_OPTIONS} onChange={setSeverity} aria-label="按严重级别筛选" />
          <Tag color={activeCount > 0 ? 'red' : 'default'}>活动告警 {activeCount} 条</Tag>
        </Space>
        <Space wrap size={8}>
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => { setLoading(true); void fetchAlerts(false); }}>刷新</Button>
        </Space>
      </div>
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取网络告警"
          description={error}
          action={<Button size="small" onClick={() => { setLoading(true); void fetchAlerts(false); }}>重试</Button>}
        />
      )}
      <DataTable
        columns={columns}
        dataSource={items}
        rowKey="id"
        loading={loading}
        pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50'], stateKey: `furnace.nms.alerts.page${deviceId ? `.${deviceId}` : ''}`, showTotal: true }}
        scroll={{ x: deviceId ? 860 : 1040 }}
        empty={status === 'active' ? '当前没有活动网络告警' : '没有符合条件的网络告警'}
      />
      <Text type="secondary" className="nms-form-hint">
        告警由 LibreNMS 规则产生并同步到 Furnace；本地确认只记录知悉状态与备注，不会关闭 LibreNMS 告警，恢复与关闭以 LibreNMS 为准。
      </Text>
      <Modal
        open={Boolean(ackTarget)}
        title={`确认告警 · ${ackTarget ? ackTarget.rule_name || 'LibreNMS 告警' : ''}`}
        onCancel={() => { if (!acking) setAckTarget(null); }}
        onOk={() => void submitAck()}
        okText="确认告警"
        cancelText="取消"
        confirmLoading={acking}
        destroyOnHidden
      >
        {ackTarget && (
          <Space orientation="vertical" size="small" style={{ width: '100%' }}>
            <Text strong>{ackTarget.device_name} · {ackTarget.rule_name || 'LibreNMS 告警'}</Text>
            <Text type="secondary">{alertSummary(ackTarget)}</Text>
            <Text type="secondary">确认仅表示已知悉该告警，不会关闭它；设备或端口恢复后告警会自动恢复。</Text>
            <Input.TextArea rows={3} maxLength={500} showCount value={ackNote} onChange={(event) => setAckNote(event.target.value)} placeholder="确认备注（可选，最多 500 字）" />
          </Space>
        )}
      </Modal>
    </Card>
  );
}
