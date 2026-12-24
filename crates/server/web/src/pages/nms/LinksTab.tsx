import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Select, Space, Tag, Typography } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText, isAbortError } from '../../lib/api';
import { deviceStatusMeta, type NmsLink } from '../../lib/nms';

const { Text } = Typography;

interface LinksTabProps {
  api: any;
  refreshKey?: number;
  deviceId?: number | null;
  onOpenDevice?: (id: number) => void;
}

/** LLDP 链路视图：展示 LibreNMS 发现的本地端口与对端设备/端口。 */
export default function LinksTab({ api, refreshKey = 0, deviceId = null, onOpenDevice }: LinksTabProps) {
  const [filterDevice, setFilterDevice] = useState<number | null>(deviceId);
  const [deviceOptions, setDeviceOptions] = useState<{ value: number; label: string }[]>([]);
  const [items, setItems] = useState<NmsLink[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  useEffect(() => setFilterDevice(deviceId), [deviceId]);

  useEffect(() => {
    if (deviceId) return undefined;
    const controller = new AbortController();
    api('/api/admin/nms/devices', { signal: controller.signal })
      .then((data) => {
        const list = Array.isArray(data?.items) ? data.items : [];
        setDeviceOptions(list.map((row: any) => ({ value: row.id, label: `${row.name} (${row.mgmt_ip || row.hostname})` })));
      })
      .catch(() => { /* 设备下拉失败不影响链路列表 */ });
    return () => controller.abort();
  }, [api, deviceId, refreshKey]);

  const load = useCallback(async (silent: boolean, signal?: AbortSignal) => {
    const query = new URLSearchParams();
    const target = deviceId || filterDevice;
    if (target) query.set('device_id', String(target));
    try {
      const data = await api(`/api/admin/nms/links${query.toString() ? `?${query}` : ''}`, signal ? { signal } : undefined);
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
  }, [api, deviceId, filterDevice]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    void load(false, controller.signal);
    return () => controller.abort();
  }, [load, refreshKey]);

  const columns = [
    {
      title: '本地设备',
      width: 190,
      render: (_: unknown, row: NmsLink) => (
        <div>
          {onOpenDevice
            ? <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.local_device_id)}>{row.local_device_name || `设备 #${row.local_device_id}`}</Button>
            : <b>{row.local_device_name || `设备 #${row.local_device_id}`}</b>}
          <div><Text type="secondary">{deviceStatusMeta(row.local_device_status).label}</Text></div>
        </div>
      ),
    },
    {
      title: '本地端口',
      width: 160,
      render: (_: unknown, row: NmsLink) => (
        <Button type="link" className="nms-link" onClick={() => onOpenDevice?.(row.local_device_id)}>
          {row.local_port_name || `端口 #${row.local_port_id}`}
        </Button>
      ),
    },
    {
      title: '对端设备',
      width: 190,
      render: (_: unknown, row: NmsLink) => (
        <div>
          {row.remote_device_id > 0 && onOpenDevice
            ? <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.remote_device_id)}>{row.remote_device_name || row.remote_hostname || `设备 #${row.remote_device_id}`}</Button>
            : <b>{row.remote_device_name || row.remote_hostname || '未识别'}</b>}
          <div><Text type="secondary">{row.remote_hostname || '未知主机名'}</Text></div>
        </div>
      ),
    },
    { title: '对端端口', width: 160, render: (_: unknown, row: NmsLink) => row.remote_port || '—' },
    {
      title: '协议',
      width: 100,
      render: (_: unknown, row: NmsLink) => <Tag color="blue">{(row.protocol || 'lldp').toUpperCase()}</Tag>,
    },
    {
      title: '状态',
      width: 90,
      render: (_: unknown, row: NmsLink) => row.active ? <Tag color="green">活动</Tag> : <Tag>历史</Tag>,
    },
  ];

  return (
    <Card className="inner-card">
      <div className="nms-toolbar">
        <Space wrap size={8}>
          {!deviceId && (
            <Select
              allowClear
              showSearch
              placeholder="按设备筛选"
              value={filterDevice}
              onChange={setFilterDevice}
              options={deviceOptions}
              optionFilterProp="label"
              style={{ minWidth: 240 }}
              aria-label="按设备筛选链路"
            />
          )}
          <Tag color="blue">链路 {items.length} 条</Tag>
          <Tag color="green">活动 {items.filter((row) => row.active).length} 条</Tag>
        </Space>
        <Space wrap size={8}>
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => { setLoading(true); void load(false); }}>刷新</Button>
        </Space>
      </div>
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取 LLDP 链路"
          description={error}
          action={<Button size="small" onClick={() => { setLoading(true); void load(false); }}>重试</Button>}
        />
      )}
      <DataTable
        columns={columns}
        dataSource={items}
        rowKey="id"
        loading={loading}
        pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50', '100'], stateKey: 'furnace.nms.links.page', showTotal: true }}
        scroll={{ x: 920 }}
        empty="暂无 LLDP 链路数据；请确认 LibreNMS 已完成链路发现并执行同步"
      />
      <Text type="secondary" className="nms-form-hint">
        链路来自 LibreNMS 的 LLDP/CDP 发现结果，仅作只读展示；对端未纳入 LibreNMS 时仅显示主机名与端口。
      </Text>
    </Card>
  );
}
