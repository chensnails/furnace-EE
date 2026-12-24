import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert, Button, Card, Input, Modal, Select, Space, Tag, Typography } from 'antd';
import { ImportOutlined, PlusOutlined, ReloadOutlined, SearchOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText, isAbortError } from '../../lib/api';
import { relativeTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import { usePolling } from '../../hooks/usePolling';
import {
  DEVICE_STATUS_OPTIONS,
  DEVICE_TYPE_OPTIONS,
  deviceStatusMeta,
  deviceTypeMeta,
  pollReportText,
  type NmsCredential,
} from '../../lib/nms';
import DeviceFormModal from './DeviceFormModal';
import ImportModal from './ImportModal';

const { Text } = Typography;

interface DevicesTabProps {
  api: any;
  credentials: NmsCredential[];
  refreshKey: number;
  onChanged: () => void;
  onOpenDevice: (id: number) => void;
  onOpenTab?: (tab: string) => void;
}

/** 网络设备台账：筛选、纳管、批量导入、编辑、删除与立即轮询。 */
export default function DevicesTab({ api, credentials, refreshKey, onChanged, onOpenDevice, onOpenTab }: DevicesTabProps) {
  const [filters, setFilters] = useState({ q: '', status: 'all', type: 'all' });
  const [items, setItems] = useState<any[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [formOpen, setFormOpen] = useState(false);
  const [editing, setEditing] = useState<any>(null);
  const [importOpen, setImportOpen] = useState(false);
  const [pollingId, setPollingId] = useState<number | null>(null);
  const filtersRef = useRef(filters);
  filtersRef.current = filters;

  const fetchDevices = useCallback(async (silent: boolean, signal?: AbortSignal) => {
    const current = filtersRef.current;
    const query = new URLSearchParams();
    if (current.q.trim()) query.set('q', current.q.trim());
    if (current.status !== 'all') query.set('status', current.status);
    if (current.type !== 'all') query.set('type', current.type);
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
  }, [fetchDevices, refreshKey, filters.q, filters.status, filters.type]);

  usePolling(() => fetchDevices(true), { intervalMs: 30_000 });

  async function pollDevice(row: any) {
    setPollingId(row.id);
    try {
      const report = await api(`/api/admin/nms/devices/${row.id}/poll`, { method: 'POST' });
      const content = `${row.name}：${pollReportText(report)}`;
      if (report?.ok) Toast.success({ content });
      else Toast.warning({ content });
      onChanged();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setPollingId(null);
    }
  }

  function removeDevice(row: any) {
    Modal.confirm({
      title: `删除设备“${row.name}”`,
      content: `删除后设备从纳管列表移除，其活动告警会自动关闭，历史指标采样保留。管理地址：${row.mgmt_ip}。`,
      okText: '删除设备',
      okButtonProps: { danger: true },
      cancelText: '取消',
      onOk: async () => {
        try {
          await api(`/api/admin/nms/devices/${row.id}`, { method: 'DELETE' });
          Toast.success({ content: `已删除设备“${row.name}”` });
          onChanged();
        } catch (reason) {
          Toast.error({ content: errorText(reason) });
          throw reason;
        }
      },
    });
  }

  const credentialName = (row: any) => {
    if (row.credential_id == null) return '';
    return credentials.find((item) => item.id === row.credential_id)?.name || row.credential_name || '';
  };

  const columns = [
    {
      title: '设备',
      width: 210,
      render: (_: unknown, row: any) => (
        <div>
          <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.id)}>{row.name}</Button>
          <div><Text type="secondary">{row.mgmt_ip}</Text></div>
        </div>
      ),
    },
    {
      title: '类型',
      width: 92,
      render: (_: unknown, row: any) => {
        const meta = deviceTypeMeta(row.device_type);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: '厂商 / 型号',
      width: 160,
      render: (_: unknown, row: any) => [row.vendor, row.model].filter(Boolean).join(' ') || '—',
    },
    {
      title: '位置',
      width: 130,
      render: (_: unknown, row: any) => (
        <div>
          {row.location || '—'}
          {row.rack && <div><Text type="secondary">机柜 {row.rack}</Text></div>}
        </div>
      ),
    },
    {
      title: '凭证',
      width: 130,
      render: (_: unknown, row: any) => credentialName(row) || <Text type="secondary">未绑定</Text>,
    },
    {
      title: '状态',
      width: 110,
      render: (_: unknown, row: any) => {
        const meta = deviceStatusMeta(row.status);
        return (
          <div>
            <Tag color={meta.color}>{meta.label}</Tag>
            {row.consecutive_failures > 0 && row.status !== 'down' && (
              <div><Text type="secondary">连续失败 {row.consecutive_failures} 次</Text></div>
            )}
          </div>
        );
      },
    },
    {
      title: '物理端口',
      width: 120,
      render: (_: unknown, row: any) => row.physical_interfaces > 0 ? (
        <div>
          <span>{row.interfaces_up}/{row.physical_interfaces} 在线</span>
          {row.physical_interfaces - row.interfaces_up > 0 && (
            <div><Text type="secondary">Down {row.physical_interfaces - row.interfaces_up}</Text></div>
          )}
        </div>
      ) : <Text type="secondary">—</Text>,
    },
    {
      title: '告警',
      width: 76,
      render: (_: unknown, row: any) => row.active_alerts > 0 ? <Tag color="red">{row.active_alerts}</Tag> : <Text type="secondary">0</Text>,
    },
    {
      title: '最近轮询',
      width: 190,
      render: (_: unknown, row: any) => (
        <div>
          <span title={row.last_poll_at || ''}>{relativeTime(row.last_poll_at)}</span>
          {row.last_error && <div><Text type="secondary" className="nms-ellipsis" title={row.last_error}>{row.last_error}</Text></div>}
        </div>
      ),
    },
    {
      title: '操作',
      width: 252,
      render: (_: unknown, row: any) => (
        <Space size={4} wrap>
          <Button size="small" onClick={() => onOpenDevice(row.id)}>详情</Button>
          <Button size="small" loading={pollingId === row.id} onClick={() => void pollDevice(row)}>立即轮询</Button>
          <Button size="small" onClick={() => { setEditing(row); setFormOpen(true); }}>编辑</Button>
          <Button size="small" danger onClick={() => removeDevice(row)}>删除</Button>
        </Space>
      ),
    },
  ];

  const hasFilters = Boolean(filters.q.trim()) || filters.status !== 'all' || filters.type !== 'all';

  return (
    <Card className="inner-card">
      {credentials.length === 0 && (
        <Alert
          style={{ marginBottom: 8 }}
          type="info"
          showIcon
          title="尚未创建 SNMP 凭证"
          description="纳管设备需要 SNMP v2c 只读团体字；请先在“凭证”页创建凭证，未绑定凭证的设备不会被自动轮询。"
          action={onOpenTab ? <Button size="small" onClick={() => onOpenTab('credentials')}>去创建凭证</Button> : undefined}
        />
      )}
      <div className="nms-toolbar">
        <Input
          allowClear
          prefix={<SearchOutlined />}
          placeholder="搜索名称、管理 IP、厂商、型号、位置"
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
        <Space wrap size={8}>
          {hasFilters && (
            <Button onClick={() => setFilters({ q: '', status: 'all', type: 'all' })}>重置</Button>
          )}
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => { setLoading(true); void fetchDevices(false); }}>刷新</Button>
          <Button icon={<ImportOutlined />} onClick={() => setImportOpen(true)}>批量导入</Button>
          <Button type="primary" icon={<PlusOutlined />} onClick={() => { setEditing(null); setFormOpen(true); }}>新增设备</Button>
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
        scroll={{ x: 1280 }}
        empty={hasFilters ? '没有符合筛选条件的网络设备' : '尚未纳管网络设备，点击“新增设备”或“批量导入”开始'}
      />
      <DeviceFormModal
        open={formOpen}
        api={api}
        device={editing}
        credentials={credentials}
        onClose={() => setFormOpen(false)}
        onSaved={onChanged}
      />
      <ImportModal
        open={importOpen}
        api={api}
        credentials={credentials}
        onClose={() => setImportOpen(false)}
        onImported={onChanged}
      />
    </Card>
  );
}
