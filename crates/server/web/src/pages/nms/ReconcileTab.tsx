import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert, Button, Card, Input, Modal, Select, Space, Tabs, Tag, Typography } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime, relativeTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import { usePolling } from '../../hooks/usePolling';
import { formatBps, severityMeta, type NmsDownPort, type NmsUnifiedAlert, type NmsUnlinkedDevice } from '../../lib/nms';

const { Text } = Typography;

interface ReconcileTabProps {
  api: any;
  refreshKey?: number;
  onChanged: () => void;
  onOpenDevice?: (id: number, tab?: string) => void;
}

const SOURCE_OPTIONS = [
  { value: 'all', label: '全部来源' },
  { value: 'network', label: '网络设备' },
  { value: 'client', label: '终端代理' },
];
const STATUS_OPTIONS = [
  { value: 'all', label: '全部状态' },
  { value: 'pending', label: '待处理' },
  { value: 'acknowledged', label: '已确认' },
];

/** 统一告警与资产对账：合并网络/终端告警，并以 Down 端口降噪与台账差异输出可处置清单。 */
export default function ReconcileTab({ api, refreshKey = 0, onChanged, onOpenDevice }: ReconcileTabProps) {
  const [subTab, setSubTab] = useState('alerts');
  const [source, setSource] = useState('all');
  const [status, setStatus] = useState('all');
  const [keyword, setKeyword] = useState('');
  const [includeIdle, setIncludeIdle] = useState(false);
  const [alerts, setAlerts] = useState<NmsUnifiedAlert[]>([]);
  const [counts, setCounts] = useState({ network: 0, client: 0, pending: 0, acknowledged: 0 });
  const [ops, setOps] = useState<any>(null);
  const [high, setHigh] = useState<any>(null);
  const [threshold, setThreshold] = useState(70);
  const [highLoading, setHighLoading] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [ackTarget, setAckTarget] = useState<NmsUnifiedAlert | null>(null);
  const [ackNote, setAckNote] = useState('');
  const [acking, setAcking] = useState(false);
  const filters = useRef({ source, status, keyword, includeIdle });
  filters.current = { source, status, keyword, includeIdle };

  const load = useCallback(async (silent: boolean, signal?: AbortSignal) => {
    const f = filters.current;
    const query = new URLSearchParams({ source: f.source, status: f.status });
    if (f.keyword.trim()) query.set('q', f.keyword.trim());
    try {
      const [a, o] = await Promise.all([
        api(`/api/admin/nms/unified-alerts?${query}`, signal ? { signal } : undefined),
        api(`/api/admin/nms/operations?include_idle=${f.includeIdle ? 1 : 0}`, signal ? { signal } : undefined),
      ]);
      setAlerts(Array.isArray(a?.items) ? a.items : []);
      setCounts(a?.counts || { network: 0, client: 0, pending: 0, acknowledged: 0 });
      setOps(o || null);
      setError('');
      return true;
    } catch (reason) {
      if (!isAbortError(reason) && !silent) setError(errorText(reason));
      return false;
    } finally {
      if (!silent && !signal?.aborted) setLoading(false);
    }
  }, [api]);

  const loadHigh = useCallback(async () => {
    setHighLoading(true);
    try {
      const data = await api(`/api/admin/nms/high-utilization?limit=20&threshold=${threshold}`);
      setHigh(data || null);
      setError('');
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setHighLoading(false);
    }
  }, [api, threshold]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    void load(false, controller.signal);
    return () => controller.abort();
  }, [load, refreshKey, source, status, keyword, includeIdle]);

  usePolling(() => load(true), { intervalMs: 60_000, enabled: subTab !== 'high', jitter: true });

  async function submitAck() {
    if (!ackTarget) return;
    setAcking(true);
    try {
      await api(ackTarget.ack_endpoint, { method: 'POST', json: { note: ackNote.trim() } });
      Toast.success({ content: `已本地确认 ${ackTarget.source === 'network' ? '网络告警' : '终端告警'}` });
      setAckTarget(null);
      setAckNote('');
      onChanged();
      void load(true);
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setAcking(false);
    }
  }

  const down = ops?.down_ports || {};
  const rec = ops?.reconciliation || {};
  const unlinked: NmsUnlinkedDevice[] = ops?.unlinked_devices || [];
  const downItems: NmsDownPort[] = down.items || [];
  const refresh = () => { setLoading(true); void load(false); };

  const alertColumns: any[] = [
    { title: '来源', width: 96, render: (_: unknown, row: NmsUnifiedAlert) => <Tag color={row.source === 'network' ? 'blue' : 'purple'}>{row.source === 'network' ? '网络设备' : '终端代理'}</Tag> },
    {
      title: '对象',
      width: 200,
      render: (_: unknown, row: NmsUnifiedAlert) => (
        <div>
          {row.device_id && onOpenDevice
            ? <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.device_id!, 'alerts')}>{row.target}</Button>
            : <b>{row.target}</b>}
          <div><Text type="secondary">{row.detail}</Text></div>
        </div>
      ),
    },
    { title: '告警', width: 170, render: (_: unknown, row: NmsUnifiedAlert) => row.rule || row.message },
    { title: '级别', width: 84, render: (_: unknown, row: NmsUnifiedAlert) => <Tag color={severityMeta(row.severity).color}>{severityMeta(row.severity).label}</Tag> },
    { title: '状态', width: 92, render: (_: unknown, row: NmsUnifiedAlert) => row.status === 'acknowledged' ? <Tag color="blue" title={row.ack_by ? humanTime(row.ack_by) : undefined}>已确认</Tag> : <Tag color="red">待处理</Tag> },
    { title: '说明', render: (_: unknown, row: NmsUnifiedAlert) => <span title={row.ack_note || ''}>{row.ack_note ? `备注：${row.ack_note}` : row.message}</span> },
    { title: '时间', width: 156, render: (_: unknown, row: NmsUnifiedAlert) => <span title={humanTime(row.timestamp)}>{relativeTime(row.timestamp)}</span> },
    {
      title: '操作',
      width: 80,
      render: (_: unknown, row: NmsUnifiedAlert) => row.status === 'pending'
        ? <Button size="small" type="primary" onClick={() => { setAckTarget(row); setAckNote(''); }}>确认</Button>
        : <Text type="secondary">—</Text>,
    },
  ];

  const downColumns: any[] = [
    { title: '分类', width: 130, render: (_: unknown, row: NmsDownPort) => <Tag color={row.category === 'link_down' ? 'red' : row.category === 'recently_active' ? 'orange' : 'default'}>{row.category === 'link_down' ? '链路中断' : row.category === 'recently_active' ? '曾有终端' : '空闲预留'}</Tag> },
    {
      title: '设备',
      width: 190,
      render: (_: unknown, row: NmsDownPort) => onOpenDevice
        ? <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.device_id)}>{row.device_name}</Button>
        : <b>{row.device_name}</b>,
    },
    { title: '端口', width: 130, render: (_: unknown, row: NmsDownPort) => <span>{row.name}<div><Text type="secondary">{row.description}</Text></div></span> },
    { title: '速率', width: 90, render: (_: unknown, row: NmsDownPort) => formatBps(row.speed_bps) },
    { title: '管理状态', width: 92, render: (_: unknown, row: NmsDownPort) => <Tag color={row.admin_status === 'up' ? 'cyan' : 'default'}>{row.admin_status}</Tag> },
    { title: '依据', render: (_: unknown, row: NmsDownPort) => row.category === 'link_down' ? '存在于活动 LLDP 链路' : row.category === 'recently_active' ? 'FDB 曾学习到终端 MAC' : '未被链路或 FDB 使用（默认折叠）' },
  ];

  const unlinkedColumns: any[] = [
    { title: '设备', width: 190, render: (_: unknown, row: NmsUnlinkedDevice) => onOpenDevice
      ? <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.id)}>{row.name}</Button>
      : <b>{row.name}</b> },
    { title: '管理 IP', width: 130, render: (_: unknown, row: NmsUnlinkedDevice) => row.mgmt_ip },
    { title: '厂商 / 型号', width: 210, render: (_: unknown, row: NmsUnlinkedDevice) => [row.vendor, row.model].filter(Boolean).join(' ') || '—' },
    { title: '序列号', width: 110, render: (_: unknown, row: NmsUnlinkedDevice) => row.serial_missing ? <Tag color="orange">缺失</Tag> : row.serial },
    { title: '标记与建议', render: (_: unknown, row: NmsUnlinkedDevice) => (
      <Space wrap size={4}>
        {row.suspect_non_network && <Tag color="red">疑似非网络设备</Tag>}
        {row.asset_candidate && <Tag color="green">候选资产 {row.asset_candidate}</Tag>}
        {row.ipam_notes && <Text type="secondary">IPAM：{row.ipam_notes}</Text>}
        {!row.suspect_non_network && !row.asset_candidate && !row.ipam_notes && <Text type="secondary">核实资产序列号后人工关联</Text>}
      </Space>
    ) },
  ];

  const highColumns: any[] = [
    { title: '设备', width: 190, render: (_: unknown, row: any) => onOpenDevice
      ? <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.device_id)}>{row.device_name}</Button>
      : <b>{row.device_name}</b> },
    { title: '端口', width: 130, render: (_: unknown, row: any) => row.name },
    { title: '速率', width: 90, render: (_: unknown, row: any) => formatBps(row.speed_bps) },
    { title: '入方向', width: 100, render: (_: unknown, row: any) => row.in_perc == null ? '—' : `${row.in_perc.toFixed(1)}%` },
    { title: '出方向', width: 100, render: (_: unknown, row: any) => row.out_perc == null ? '—' : `${row.out_perc.toFixed(1)}%` },
    { title: '峰值', width: 100, render: (_: unknown, row: any) => <Tag color={(row.peak_perc || 0) >= 85 ? 'red' : 'orange'}>{(row.peak_perc || 0).toFixed(1)}%</Tag> },
    { title: '采样时间', width: 156, render: (_: unknown, row: any) => <span title={humanTime(row.last_polled_at)}>{relativeTime(row.last_polled_at)}</span> },
  ];

  return (
    <Card className="inner-card">
      <div className="nms-toolbar">
        <Space wrap size={8}>
          <Tag color={counts.pending > 0 ? 'red' : 'green'}>统一告警 {alerts.length} 条（网络 {counts.network} / 终端 {counts.client}）</Tag>
          <Tag color={(down.attention || 0) > 0 ? 'orange' : 'green'}>需关注 Down 口 {down.attention || 0} 个</Tag>
          <Tag color={(rec.unlinked || 0) > 0 ? 'orange' : 'green'}>未关联资产 {rec.unlinked || 0} 台</Tag>
        </Space>
        <Button icon={<ReloadOutlined />} loading={loading} onClick={refresh}>刷新</Button>
      </div>
      {error && <Alert style={{ marginBottom: 8 }} type="error" showIcon title="无法读取统一告警与对账数据" description={error} action={<Button size="small" onClick={refresh}>重试</Button>} />}
      <Tabs
        size="small"
        activeKey={subTab}
        onChange={setSubTab}
        items={[
          {
            key: 'alerts',
            label: `统一告警 (${alerts.length})`,
            children: (
              <>
                <div className="nms-toolbar">
                  <Space wrap size={8}>
                    <Select value={source} options={SOURCE_OPTIONS} onChange={setSource} aria-label="按告警来源筛选" />
                    <Select value={status} options={STATUS_OPTIONS} onChange={setStatus} aria-label="按告警状态筛选" />
                    <Input.Search allowClear value={keyword} onChange={(e) => setKeyword(e.target.value)} placeholder="搜索对象/规则/说明" style={{ width: 220 }} aria-label="搜索告警" />
                  </Space>
                </div>
                <DataTable
                  columns={alertColumns}
                  dataSource={alerts}
                  rowKey="uid"
                  loading={loading}
                  pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50'], stateKey: 'furnace.nms.unified.page', showTotal: true }}
                  scroll={{ x: 1120 }}
                  empty="当前没有符合条件的活动告警"
                />
                <Text type="secondary" className="nms-form-hint">
                  网络告警来自 LibreNMS 只读快照，终端告警来自 agnet 监测；两类确认均只记录本地知悉状态，不修改 LibreNMS 或恢复后的告警历史。
                </Text>
              </>
            ),
          },
          {
            key: 'down',
            label: `Down 端口 (${down.attention || 0})`,
            children: (
              <>
                <div className="nms-toolbar">
                  <Space wrap size={8}>
                    <Tag color="orange">已折叠空闲预留口 {down.idle_suppressed || 0} 个</Tag>
                    {(down.by_device || []).slice(0, 4).map((d: any) => <Tag key={d.device}>{d.device}：{d.count}</Tag>)}
                  </Space>
                  <Button size="small" onClick={() => setIncludeIdle((v) => !v)}>{includeIdle ? '仅看需关注端口' : '显示全部端口'}</Button>
                </div>
                <DataTable
                  columns={downColumns}
                  dataSource={downItems}
                  rowKey="id"
                  loading={loading}
                  pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50'], stateKey: 'furnace.nms.down.page', showTotal: true }}
                  scroll={{ x: 1040 }}
                  empty="没有需关注的 Down 端口"
                />
                <Text type="secondary" className="nms-form-hint">
                  降噪口径：出现在活动 LLDP 链路或曾被 FDB 学习到终端 MAC 的 Down 口优先展示；未插线/预留口默认折叠，避免大量空口噪音淹没真实故障。
                </Text>
              </>
            ),
          },
          {
            key: 'reconcile',
            label: `资产对账 (${rec.unlinked || 0})`,
            children: (
              <>
                <div className="nms-toolbar">
                  <Space wrap size={8}>
                    <Tag color="orange">序列号缺失 {rec.serial_missing || 0}</Tag>
                    <Tag color="red">疑似非网络设备 {rec.suspect_non_network || 0}</Tag>
                    <Tag>人工覆盖 {rec.overrides || 0}</Tag>
                    <Tag>序列号不一致 {rec.serial_mismatch || 0}</Tag>
                    <Tag>重复关联 {Array.isArray(rec.duplicate_asset) ? rec.duplicate_asset.length : 0}</Tag>
                  </Space>
                </div>
                <DataTable
                  columns={unlinkedColumns}
                  dataSource={unlinked}
                  rowKey="id"
                  loading={loading}
                  pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50'], stateKey: 'furnace.nms.unlinked.page', showTotal: true }}
                  scroll={{ x: 900 }}
                  empty="全部设备均已关联资产"
                />
                <Text type="secondary" className="nms-form-hint">
                  差异来自 LibreNMS 设备序列号、管理 IP 与 IT 资产台账的只读比对；人工关联置 asset_override 后不会被周期同步覆盖。
                </Text>
              </>
            ),
          },
          {
            key: 'high',
            label: '高利用率端口',
            children: (
              <>
                <div className="nms-toolbar">
                  <Space wrap size={8}>
                    <Select
                      value={threshold}
                      options={[{ value: 50, label: '≥ 50%' }, { value: 70, label: '≥ 70%' }, { value: 85, label: '≥ 85%' }]}
                      onChange={setThreshold}
                      aria-label="利用率阈值"
                    />
                    {high && <Tag>候选 {high.candidates} 个 · 实测 {high.fetched} 个 · 超阈值 {high.total} 个</Tag>}
                  </Space>
                  <Button type="primary" loading={highLoading} onClick={() => void loadHigh()}>按需读取实时速率</Button>
                </div>
                <DataTable
                  columns={highColumns}
                  dataSource={high?.items || []}
                  rowKey="id"
                  loading={highLoading}
                  pagination={{ pageSize: 20, stateKey: 'furnace.nms.high.page', showTotal: true }}
                  scroll={{ x: 960 }}
                  empty="点击「按需读取实时速率」检查上联与高扇出端口；结果缓存 60 秒"
                />
                <Text type="secondary" className="nms-form-hint">
                  仅读取 LLDP 上联口与 FDB 扇出最高的端口（最多 60 个），不轮询全部 3420 个端口；速率来自 LibreNMS v0 实时接口，缓存 60 秒。
                </Text>
              </>
            ),
          },
        ]}
      />
      <Modal
        open={Boolean(ackTarget)}
        title={`本地确认 · ${ackTarget ? ackTarget.source === 'network' ? '网络告警' : '终端告警' : ''}`}
        onCancel={() => { if (!acking) setAckTarget(null); }}
        onOk={() => void submitAck()}
        okText="确认告警"
        cancelText="取消"
        confirmLoading={acking}
        destroyOnHidden
      >
        {ackTarget && (
          <Space orientation="vertical" size="small" style={{ width: '100%' }}>
            <Text strong>{ackTarget.target} · {ackTarget.rule}</Text>
            <Text type="secondary">{ackTarget.message}</Text>
            <Text type="secondary">仅记录本地知悉状态与备注，不会关闭 LibreNMS 告警或改变终端监测状态。</Text>
            <Input.TextArea rows={3} maxLength={500} showCount value={ackNote} onChange={(event) => setAckNote(event.target.value)} placeholder="确认备注（可选，最多 500 字）" />
          </Space>
        )}
      </Modal>
    </Card>
  );
}
