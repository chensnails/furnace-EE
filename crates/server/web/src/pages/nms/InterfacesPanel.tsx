import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Progress, Space, Switch, Tag, Typography } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText, isAbortError } from '../../lib/api';
import { formatPercent, humanTime, relativeTime } from '../../lib/format';
import { usePolling } from '../../hooks/usePolling';
import { formatBps, operStatusMeta, type NmsInterface } from '../../lib/nms';

const { Text } = Typography;

interface InterfacesPanelProps {
  api: any;
  deviceId: number;
  version: number;
}

/** 设备端口列表：展示物理/虚拟接口状态、速率、利用率与错包增量。 */
export default function InterfacesPanel({ api, deviceId, version }: InterfacesPanelProps) {
  const [includeVirtual, setIncludeVirtual] = useState(false);
  const [items, setItems] = useState<NmsInterface[]>([]);
  const [counts, setCounts] = useState({ total: 0, physical: 0, physical_up: 0, physical_down: 0 });
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  const load = useCallback(async (silent: boolean, signal?: AbortSignal) => {
    try {
      const query = includeVirtual ? '?include_virtual=1' : '';
      const data = await api(`/api/admin/nms/devices/${deviceId}/interfaces${query}`, signal ? { signal } : undefined);
      setItems(Array.isArray(data?.items) ? data.items : []);
      setCounts(data?.counts || { total: 0, physical: 0, physical_up: 0, physical_down: 0 });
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
  }, [api, deviceId, includeVirtual]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    void load(false, controller.signal);
    return () => controller.abort();
  }, [load, version]);

  usePolling(() => load(true), { intervalMs: 30_000 });

  const columns = [
    {
      title: '端口',
      width: 220,
      render: (_: unknown, row: NmsInterface) => (
        <div className="nms-port-cell">
          <Space size={4} wrap>
            <b>{row.if_name || `#${row.if_index}`}</b>
            {!row.is_physical && <Tag>虚拟</Tag>}
          </Space>
          <Text type="secondary" className="nms-ellipsis" title={row.if_descr || row.if_alias || ''}>{row.if_descr || row.if_alias || `ifIndex ${row.if_index}`}</Text>
        </div>
      ),
    },
    {
      title: '状态',
      width: 130,
      render: (_: unknown, row: NmsInterface) => {
        const meta = operStatusMeta(row.oper_status);
        return (
          <div>
            <Tag color={meta.color}>{meta.label}</Tag>
            {row.admin_status !== 1 && <div><Text type="secondary">管理状态 Down</Text></div>}
            {row.high_util_since && <div><Text type="secondary">高利用率自 {relativeTime(row.high_util_since)}</Text></div>}
          </div>
        );
      },
    },
    { title: '链路速率', width: 100, render: (_: unknown, row: NmsInterface) => formatBps(row.speed_bps) },
    { title: '入向', width: 100, render: (_: unknown, row: NmsInterface) => formatBps(row.in_bps) },
    { title: '出向', width: 100, render: (_: unknown, row: NmsInterface) => formatBps(row.out_bps) },
    {
      title: '利用率',
      width: 180,
      render: (_: unknown, row: NmsInterface) => (
        <div className="nms-usage">
          <Progress percent={Math.min(100, Math.round(row.utilization_percent || 0))} size="small" showInfo={false} status={row.utilization_percent >= 100 ? 'exception' : 'normal'} />
          <span>{formatPercent(row.utilization_percent)}</span>
        </div>
      ),
    },
    {
      title: '错包（本次间隔）',
      width: 140,
      render: (_: unknown, row: NmsInterface) => {
        const total = Number(row.in_errors_delta || 0) + Number(row.out_errors_delta || 0);
        if (!total) return <Text type="secondary">0</Text>;
        return (
          <div>
            <Tag color="orange">{total}</Tag>
            <div><Text type="secondary">入 {row.in_errors_delta} / 出 {row.out_errors_delta}</Text></div>
          </div>
        );
      },
    },
    {
      title: 'MAC / MTU',
      width: 170,
      render: (_: unknown, row: NmsInterface) => (
        <div>
          <span>{row.mac_address || '—'}</span>
          {row.mtu > 0 && <div><Text type="secondary">MTU {row.mtu}</Text></div>}
        </div>
      ),
    },
    {
      title: '最近变化',
      width: 110,
      render: (_: unknown, row: NmsInterface) => <span title={humanTime(row.last_change_at)}>{relativeTime(row.last_change_at)}</span>,
    },
  ];

  return (
    <Card className="inner-card">
      <div className="nms-toolbar">
        <Space wrap size={8}>
          <Switch checked={includeVirtual} onChange={setIncludeVirtual} checkedChildren="含虚拟" unCheckedChildren="仅物理" aria-label="是否显示虚拟接口" />
          <Tag color="blue">物理端口 {counts.physical}</Tag>
          <Tag color="green">在线 {counts.physical_up}</Tag>
          <Tag color={counts.physical_down > 0 ? 'red' : 'default'}>Down {counts.physical_down}</Tag>
          {includeVirtual && <Tag>全部接口 {counts.total}</Tag>}
        </Space>
        <Space wrap size={8}>
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => { setLoading(true); void load(false); }}>刷新端口</Button>
        </Space>
      </div>
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取端口信息"
          description={error}
          action={<Button size="small" onClick={() => { setLoading(true); void load(false); }}>重试</Button>}
        />
      )}
      <DataTable
        columns={columns}
        dataSource={items}
        rowKey="if_index"
        loading={loading}
        pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50', '100'], stateKey: `furnace.nms.interfaces.page.${deviceId}`, showTotal: true }}
        scroll={{ x: 1180 }}
        empty="暂无端口数据；请点击右上角“立即轮询”完成一次采集"
      />
    </Card>
  );
}
