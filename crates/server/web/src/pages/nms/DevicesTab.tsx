import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert, Button, Card, Input, Select, Space, Tag, Typography } from 'antd';
import { ExportOutlined, ReloadOutlined, SearchOutlined, SyncOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime, relativeTime } from '../../lib/format';
import {
  DEVICE_STATUS_OPTIONS,
  DEVICE_TYPE_OPTIONS,
  assetMatchLabel,
  deviceStatusMeta,
  deviceTypeMeta,
  type NmsDevice,
} from '../../lib/nms';

const { Text } = Typography;

interface DevicesTabProps {
  api: any;
  refreshKey: number;
  onOpenDevice: (id: number) => void;
  onOpenTab?: (tab: string) => void;
  onSync?: () => Promise<unknown>;
  syncing?: boolean;
  baseUrl?: string;
}

const LINKED_OPTIONS = [
  { value: 'all', label: '全部关联' },
  { value: 'yes', label: '已关联资产' },
  { value: 'no', label: '未关联资产' },
];

/** 网络设备台账：来自 LibreNMS 同步快照，支持筛选、资产关联查看与深链跳转。 */
export default function DevicesTab({
  api,
  refreshKey,
  onOpenDevice,
  onSync,
  syncing,
  baseUrl = '',
}: DevicesTabProps) {
  const [filters, setFilters] = useState({ q: '', status: 'all', type: 'all', linked: 'all' });
  const [items, setItems] = useState<NmsDevice[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const filtersRef = useRef(filters);
  filtersRef.current = filters;

  const fetchDevices = useCallback(async (silent: boolean, signal?: AbortSignal) => {
    const current = filtersRef.current;
    const query = new URLSearchParams();
    if (current.q.trim()) query.set('q', current.q.trim());
    if (current.status !== 'all') query.set('status', current.status);
    if (current.type !== 'all') query.set('type', current.type);
    if (current.linked !== 'all') query.set('linked', current.linked);
    try {
      const data = await api(`/api/admin/nms/devices${query.toString() ? `?${query}` : ''}`, signal ? { signal } : undefined);
      setItems(Array.isArray(data?.items) ? data.items : []);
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
  }, [api]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    const timer = window.setTimeout(() => { void fetchDevices(false, controller.signal); }, 180);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [fetchDevices, refreshKey, filters.q, filters.status, filters.type, filters.linked]);

  const deviceUrl = (row: NmsDevice) => baseUrl
    ? `${baseUrl}/device/${encodeURIComponent(row.hostname)}`
    : '';

  const columns = [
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
      width: 92,
      render: (_: unknown, row: NmsDevice) => {
        const meta = deviceTypeMeta(row.device_type);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: '厂商 / 型号',
      width: 160,
      render: (_: unknown, row: NmsDevice) => [row.vendor, row.model].filter(Boolean).join(' ') || '—',
    },
    {
      title: '位置',
      width: 130,
      render: (_: unknown, row: NmsDevice) => row.location || '—',
    },
    {
      title: '资产关联',
      width: 180,
      render: (_: unknown, row: NmsDevice) => row.asset_code
        ? (
          <div>
            <b>{row.asset_code}</b>
            <div><Text type="secondary">{assetMatchLabel(row.asset_match)}{row.asset_name ? ` · ${row.asset_name}` : ''}</Text></div>
          </div>
        )
        : (row.ipam_notes
          ? <Text type="secondary" title={row.ipam_notes}>IPAM 备注：{row.ipam_notes}</Text>
          : <Text type="secondary">未关联</Text>),
    },
    {
      title: '状态',
      width: 110,
      render: (_: unknown, row: NmsDevice) => {
        const meta = deviceStatusMeta(row.status);
        return (
          <div>
            <Tag color={meta.color}>{meta.label}</Tag>
            {(row.disabled || row.ignored) && (
              <div><Text type="secondary">{row.disabled ? '已停用' : '已忽略'}</Text></div>
            )}
          </div>
        );
      },
    },
    {
      title: '物理端口',
      width: 110,
      render: (_: unknown, row: NmsDevice) => row.ports_total > 0
        ? (
          <div>
            <span>{row.ports_total - row.ports_down}/{row.ports_total} 在线</span>
            {row.ports_down > 0 && <div><Text type="secondary">Down {row.ports_down}</Text></div>}
          </div>
        )
        : <Text type="secondary">—</Text>,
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
      width: 180,
      render: (_: unknown, row: NmsDevice) => (
        <Space size={4} wrap>
          <Button size="small" onClick={() => onOpenDevice(row.id)}>详情</Button>
          {deviceUrl(row) && (
            <Button
              size="small"
              icon={<ExportOutlined />}
              href={deviceUrl(row)}
              target="_blank"
              rel="noreferrer"
            >
              LibreNMS
            </Button>
          )}
        </Space>
      ),
    },
  ];

  const hasFilters = Boolean(filters.q.trim()) || filters.status !== 'all' || filters.type !== 'all' || filters.linked !== 'all';

  return (
    <Card className="inner-card">
      <div className="nms-toolbar">
        <Space wrap size={8}>
          <Input
            allowClear
            prefix={<SearchOutlined />}
            placeholder="搜索名称、IP、主机名、序列号、厂商、资产编码"
            value={filters.q}
            onChange={(event) => setFilters((prev) => ({ ...prev, q: event.target.value }))}
          />
          <Select
            value={filters.status}
            options={DEVICE_STATUS_OPTIONS}
            onChange={(value) => setFilters((prev) => ({ ...prev, status: value }))}
            aria-label="按状态筛选"
          />
          <Select
            value={filters.type}
            options={[{ value: 'all', label: '全部类型' }, ...DEVICE_TYPE_OPTIONS]}
            onChange={(value) => setFilters((prev) => ({ ...prev, type: value }))}
            aria-label="按类型筛选"
          />
          <Select
            value={filters.linked}
            options={LINKED_OPTIONS}
            onChange={(value) => setFilters((prev) => ({ ...prev, linked: value }))}
            aria-label="按资产关联筛选"
          />
        </Space>
        <Space wrap size={8}>
          {hasFilters && (
            <Button onClick={() => setFilters({ q: '', status: 'all', type: 'all', linked: 'all' })}>重置</Button>
          )}
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => { setLoading(true); void fetchDevices(false); }}>刷新</Button>
          {onSync && <Button icon={<SyncOutlined />} loading={syncing} onClick={() => void onSync()}>立即同步</Button>}
        </Space>
      </div>
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取网络设备列表"
          description={error}
          action={<Button size="small" onClick={() => { setLoading(true); void fetchDevices(false); }}>重试</Button>}
        />
      )}
      <DataTable
        columns={columns}
        dataSource={items}
        rowKey="id"
        loading={loading}
        pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50', '100'], stateKey: 'furnace.nms.devices.page', showTotal: true }}
        scroll={{ x: 1500 }}
        empty={hasFilters ? '没有符合筛选条件的网络设备' : '尚未同步到网络设备，请先在“接入设置”配置 LibreNMS 并同步'}
      />
      <Text type="secondary" className="nms-form-hint">
        本列表为 LibreNMS 只读快照，不可直接增删改设备；若需调整采集或告警规则，请前往 LibreNMS 管理端。
      </Text>
    </Card>
  );
}
