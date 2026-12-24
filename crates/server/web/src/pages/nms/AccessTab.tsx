import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Checkbox, Input, Space, Tag, Typography } from 'antd';
import { ExportOutlined, ReloadOutlined, SearchOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import Stat from '../../components/Stat';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime, relativeTime } from '../../lib/format';
import {
  confidenceMeta,
  evidenceMeta,
  formatSpeed,
  operStatusMeta,
  ownerMatchMeta,
  type NmsAccessHit,
  type NmsAccessResponse,
  type NmsAccessSummary,
} from '../../lib/nms';

const { Text } = Typography;

interface AccessTabProps {
  api: any;
  baseUrl?: string;
  initialQuery?: string;
  onOpenDevice?: (id: number, tab?: string) => void;
}

const EMPTY_SUMMARY: NmsAccessSummary = {
  fdb_entries: 0,
  mac_addresses: 0,
  active_ports: 0,
  known_macs: 0,
  total_client_macs: 0,
  coverage_percent: 0,
  fdb_synced_at: '',
};

/** 终端 → 接入交换机端口定位：融合 LibreNMS FDB 与终端绑定 / IPAM 地址台账。 */
export default function AccessTab({ api, baseUrl = '', initialQuery = '', onOpenDevice }: AccessTabProps) {
  const [input, setInput] = useState(initialQuery);
  const [query, setQuery] = useState(initialQuery);
  const [data, setData] = useState<NmsAccessResponse | null>(null);
  const [showAll, setShowAll] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  // 深链 q 参数变化时同步搜索词（同页内从 IP 管理/搜索再次跳转）；手动输入不会触发。
  useEffect(() => {
    setInput(initialQuery);
    setQuery(initialQuery);
  }, [initialQuery]);

  const load = useCallback(async (signal?: AbortSignal) => {
    const params = new URLSearchParams();
    if (query.trim()) params.set('q', query.trim());
    try {
      const response = await api(`/api/admin/nms/access${params.toString() ? `?${params}` : ''}`, signal ? { signal } : undefined);
      setData(response || null);
      setError('');
      return true;
    } catch (reason) {
      if (!isAbortError(reason)) setError(errorText(reason));
      return false;
    } finally {
      if (!signal?.aborted) setLoading(false);
    }
  }, [api, query]);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  const summary = data?.summary || EMPTY_SUMMARY;
  const items = data?.items || [];
  const visibleItems = showAll ? items : items.filter((row) => row.primary);
  const columns = [
    {
      title: '终端',
      width: 180,
      render: (_: unknown, row: NmsAccessHit) => (
        <div>
          {row.hostname ? <b>{row.hostname}</b> : <Text type="secondary">未识别终端</Text>}
          <div><Text type="secondary" title={row.client_id}>{row.client_id ? `终端 ${row.client_id.slice(0, 8)}` : '仅 FDB MAC'}</Text></div>
        </div>
      ),
    },
    {
      title: 'IP 地址',
      width: 150,
      render: (_: unknown, row: NmsAccessHit) => row.ip_addresses.length
        ? row.ip_addresses.map((ip) => <div key={ip}>{ip}</div>)
        : <Text type="secondary">—</Text>,
    },
    {
      title: 'MAC 地址',
      width: 160,
      render: (_: unknown, row: NmsAccessHit) => <span className="nms-ellipsis" title={row.mac}>{row.mac_formatted || row.mac}</span>,
    },
    {
      title: '使用人',
      width: 180,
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
      title: '接入交换机',
      width: 190,
      render: (_: unknown, row: NmsAccessHit) => (
        <div>
          {onOpenDevice
            ? <Button type="link" className="nms-link" onClick={() => onOpenDevice(row.port.device_id, 'access')}>{row.port.device_name || `设备 #${row.port.device_id}`}</Button>
            : <b>{row.port.device_name || `设备 #${row.port.device_id}`}</b>}
          <div><Text type="secondary">{row.port.device_ip || row.port.device_asset_code || ''}</Text></div>
        </div>
      ),
    },
    {
      title: '接入端口',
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
    {
      title: 'LibreNMS',
      width: 96,
      render: (_: unknown, row: NmsAccessHit) => baseUrl && row.port.device_ip
        ? (
          <Button
            size="small"
            type="link"
            icon={<ExportOutlined />}
            href={`${baseUrl}/device/${encodeURIComponent(row.port.device_ip)}/ports`}
            target="_blank"
            rel="noreferrer"
          >
            端口
          </Button>
        )
        : <Text type="secondary">—</Text>,
    },
  ];

  return (
    <Card className="inner-card">
      <div className="stat-grid">
        <Stat label="FDB 学习记录" value={summary.fdb_entries} description={`${summary.mac_addresses} 个终端 MAC`} />
        <Stat label="活跃接入端口" value={summary.active_ports} description="有 MAC 学习记录的端口" />
        <Stat label="已识别终端" value={summary.known_macs} description={`已关联使用人 ${summary.owner_matched_macs ?? 0} 个 MAC`} />
        <Stat label="定位覆盖率" value={`${summary.coverage_percent}%`} description={`FDB 同步 ${relativeTime(summary.fdb_synced_at)}`} />
      </div>
      <div className="nms-toolbar">
        <Space wrap size={8}>
          <Input.Search
            allowClear
            enterButton={<><SearchOutlined /> 定位</>}
            placeholder="输入 IP、MAC、主机名、使用人或资产编码"
            value={input}
            onChange={(event) => setInput(event.target.value)}
            onSearch={(value) => setQuery(value)}
            style={{ width: 420, maxWidth: '100%' }}
            aria-label="查询终端接入端口"
          />
          <Tag color="blue">最佳匹配 {data?.primary_total ?? 0} 个终端</Tag>
          {items.length > (data?.primary_total ?? 0) && (
            <Checkbox checked={showAll} onChange={(event) => setShowAll(event.target.checked)}>
              显示全部 {items.length} 条候选端口
            </Checkbox>
          )}
        </Space>
        <Space wrap size={8}>
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>刷新</Button>
        </Space>
      </div>
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取终端接入定位"
          description={error}
          action={<Button size="small" onClick={() => void load()}>重试</Button>}
        />
      )}
      <DataTable
        columns={columns}
        dataSource={visibleItems}
        rowKey="fdb_id"
        loading={loading}
        pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50', '100'], stateKey: 'furnace.nms.access.page', showTotal: true }}
        scroll={{ x: 1800 }}
        empty={query ? '未找到该终端的 FDB 接入记录；请核对 IP / MAC / 使用人或执行立即同步' : '暂无 FDB 数据；同步 LibreNMS 后即可查询终端接入端口'}
      />
      <Text type="secondary" className="nms-form-hint">
        定位依据：LibreNMS 已采集的交换机 FDB（端口 MAC 学习表）与 Furnace 终端网卡绑定、IPAM 地址台账融合；使用人来自「终端 → 资产关联 → IT 资产台账」或 IPAM 登记，优先人工确认。端口置信度综合证据来源、端口状态、上联/聚合口 MAC 学习规模与多端口命中情况计算，默认仅显示每个终端的最佳接入端口，可展开查看全部候选；匹配不到使用人时显示「未匹配」。结果仅作只读参考。
      </Text>
    </Card>
  );
}
