import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Space, Tag, Typography } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime, relativeTime } from '../../lib/format';
import {
  confidenceMeta,
  evidenceMeta,
  formatSpeed,
  operStatusMeta,
  ownerMatchMeta,
  type NmsAccessHit,
  type NmsDeviceAccessResponse,
} from '../../lib/nms';

const { Text } = Typography;

interface DeviceAccessTabProps {
  api: any;
  deviceId: number;
  version?: number;
}

/** 设备详情内的「接入终端」反查：按交换机端口列出 FDB 学习到的终端与身份线索。 */
export default function DeviceAccessTab({ api, deviceId, version = 0 }: DeviceAccessTabProps) {
  const [data, setData] = useState<NmsDeviceAccessResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  const load = useCallback(async (signal?: AbortSignal) => {
    try {
      const response = await api(`/api/admin/nms/devices/${deviceId}/access`, signal ? { signal } : undefined);
      setData(response || null);
      setError('');
      return true;
    } catch (reason) {
      if (!isAbortError(reason)) setError(errorText(reason));
      return false;
    } finally {
      if (!signal?.aborted) setLoading(false);
    }
  }, [api, deviceId]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    void load(controller.signal);
    return () => controller.abort();
  }, [load, version]);

  const items = data?.items || [];
  const columns = [
    {
      title: '端口',
      width: 170,
      render: (_: unknown, row: NmsAccessHit) => (
        <div>
          <b>{row.port.name || `端口 #${row.port.id}`}</b>
          <div><Text type="secondary">VLAN {row.port.vlan || '—'} · {formatSpeed(row.port.speed_bps)} · 学习 {row.port.mac_count} 个 MAC</Text></div>
        </div>
      ),
    },
    {
      title: '端口状态',
      width: 90,
      render: (_: unknown, row: NmsAccessHit) => {
        const meta = operStatusMeta(row.port.oper_status);
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    {
      title: '终端 MAC',
      width: 160,
      render: (_: unknown, row: NmsAccessHit) => <span className="nms-ellipsis" title={row.mac}>{row.mac_formatted || row.mac}</span>,
    },
    {
      title: '终端主机名',
      width: 180,
      render: (_: unknown, row: NmsAccessHit) => row.hostname
        ? <b>{row.hostname}</b>
        : <Text type="secondary">未识别终端</Text>,
    },
    {
      title: 'IP 地址',
      width: 150,
      render: (_: unknown, row: NmsAccessHit) => row.ip_addresses.length
        ? row.ip_addresses.map((ip) => <div key={ip}>{ip}</div>)
        : <Text type="secondary">—</Text>,
    },
    {
      title: '使用人',
      width: 170,
      render: (_: unknown, row: NmsAccessHit) => {
        const meta = ownerMatchMeta(row.owner_match);
        return (
          <div>
            {row.owner ? <b title={row.owner_email || undefined}>{row.owner}</b> : <Text type="secondary">未匹配</Text>}
            <div><Text type="secondary">{row.owner_department || row.client_asset_code || row.owner_code || '—'}</Text></div>
            <Tag color={meta.color} style={{ marginTop: 2 }}>{meta.label}</Tag>
          </div>
        );
      },
    },
    {
      title: '置信度',
      width: 100,
      render: (_: unknown, row: NmsAccessHit) => {
        const meta = confidenceMeta(row.confidence);
        return <Tag color={meta.color} title={`评分 ${row.confidence}`}>{meta.label} · {row.confidence}</Tag>;
      },
    },
    {
      title: '证据链',
      width: 220,
      render: (_: unknown, row: NmsAccessHit) => (
        <Space wrap size={4}>
          {(row.evidence || []).map((label) => <Tag key={label} color={evidenceMeta(label).color}>{label}</Tag>)}
        </Space>
      ),
    },
    {
      title: 'FDB 最近学习',
      width: 160,
      render: (_: unknown, row: NmsAccessHit) => <span title={humanTime(row.port.fdb_updated_at)}>{relativeTime(row.port.fdb_updated_at)}</span>,
    },
  ];

  return (
    <Card className="inner-card">
      <div className="nms-toolbar">
        <Space wrap size={8}>
          <Tag color="blue">接入终端 {items.length} 条</Tag>
          <Tag color="green">活跃端口 {data?.active_ports || 0} 个</Tag>
        </Space>
        <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>刷新</Button>
      </div>
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取设备接入终端"
          description={error}
          action={<Button size="small" onClick={() => void load()}>重试</Button>}
        />
      )}
      <DataTable
        columns={columns}
        dataSource={items}
        rowKey="fdb_id"
        loading={loading}
        pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50', '100'], stateKey: 'furnace.nms.device-access.page', showTotal: true }}
        scroll={{ x: 1400 }}
        empty="该设备暂无 FDB 终端学习记录；交换机需开启 MAC 地址表学习并由 LibreNMS 采集"
      />
      <Text type="secondary" className="nms-form-hint">
        接入终端由 LibreNMS FDB 与 Furnace 终端网卡绑定 / IPAM 台账融合推断，使用人来自终端↔资产关联（人工确认优先）或 IPAM 登记；可在全局「接入定位」标签按 IP、MAC 或使用人反查端口。
      </Text>
    </Card>
  );
}
