import { useCallback, useEffect, useMemo, useState } from 'react';
import { Alert, Button, Card, Input, Modal, Segmented, Space, Tag, Typography } from 'antd';
import { ReloadOutlined, SyncOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText } from '../../lib/api';
import { Toast } from '../../lib/toast';
import type { IpamNetwork } from './types';

const { Text } = Typography;

const REASON_LABEL: Record<string, string> = {
  loopback: '回环地址',
  special: '特殊用途地址',
  public: '公网地址',
  interconnect: '设备互联段',
  small_subnet: '掩码过短',
  sparse_arp: 'ARP 主机不足',
  ipam_overlap: '与现有 IPAM 网段重叠',
};

const STATUS_LABEL: Record<string, { text: string; color: string }> = {
  new: { text: '待导入', color: 'blue' },
  matched: { text: '已匹配', color: 'green' },
  filtered: { text: '需过滤', color: 'default' },
};

interface Props {
  api: (path: string, options?: any) => Promise<any>;
  networks: IpamNetwork[];
  onChanged: () => void;
}

const EMPTY_FORM = { name_prefix: 'NMS 发现 ', site: '', vlan: '', description: '' };

export default function DiscoveryTab({ api, networks, onChanged }: Props) {
  const [data, setData] = useState<any>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [statusFilter, setStatusFilter] = useState('all');
  const [search, setSearch] = useState('');
  const [selected, setSelected] = useState<string[]>([]);
  const [modalOpen, setModalOpen] = useState(false);
  const [form, setForm] = useState(EMPTY_FORM);
  const [saving, setSaving] = useState(false);
  const [backfillBusy, setBackfillBusy] = useState(false);

  const load = useCallback(async (refresh = false) => {
    setLoading(true);
    try {
      const result = await api(`/api/admin/nms/subnets?status=all${refresh ? '&refresh=1' : ''}`);
      setData(result);
      setError('');
      setSelected((prev) => (Array.isArray(result?.items) ? prev.filter((cidr) => result.items.some((item: any) => item.cidr === cidr && item.status === 'new')) : []));
    } catch (reason) {
      setError(errorText(reason));
    } finally {
      setLoading(false);
    }
  }, [api]);

  useEffect(() => { void load(); }, [load]);

  const items = useMemo(() => {
    const query = search.trim().toLowerCase();
    return (data?.items || []).filter((item: any) =>
      (statusFilter === 'all' || item.status === statusFilter) &&
      (!query || String(item.cidr).toLowerCase().includes(query))
    );
  }, [data, statusFilter, search]);

  const summary = data?.summary || {};

  async function submitImport() {
    if (!selected.length) return;
    setSaving(true);
    try {
      const result = await api('/api/admin/nms/subnets/import', {
        method: 'POST',
        json: { ...form, cidrs: selected, backfill: true },
      });
      const count = result?.imported?.length || 0;
      const hosts = result?.hosts_created || 0;
      const filled = result?.backfill?.status_allocated || 0;
      if (count) {
        Toast.success({ content: `已导入 ${count} 个网段、${hosts} 个地址，ARP 回填 ${filled} 条占用` });
      } else {
        Toast.warning({ content: '所选网段均已被导入或与现有网段重叠' });
      }
      setSelected([]);
      setModalOpen(false);
      onChanged();
      await load(true);
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSaving(false);
    }
  }

  async function runBackfill() {
    setBackfillBusy(true);
    try {
      const result = await api('/api/admin/nms/arp/backfill', { method: 'POST', json: {} });
      Toast.success({
        content: `ARP 回填完成：补 MAC ${result?.mac_filled ?? 0} 条，标记占用 ${result?.status_allocated ?? 0} 条${result?.conflicting ? `，冲突跳过 ${result.conflicting} 条` : ''}`,
      });
      onChanged();
      await load(true);
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setBackfillBusy(false);
    }
  }

  const columns = [
    { title: 'NMS 网段', dataIndex: 'cidr', width: 150, render: (value: string) => <Text code>{value}</Text> },
    {
      title: '状态', dataIndex: 'status', width: 150,
      render: (status: string, row: any) => {
        const meta = STATUS_LABEL[status] || STATUS_LABEL.filtered;
        const label = status === 'filtered' && row.reason ? `${meta.text} · ${REASON_LABEL[row.reason] || row.reason}` : meta.text;
        return <Tag color={meta.color}>{label}</Tag>;
      },
    },
    { title: 'ARP 主机', dataIndex: 'arp_hosts', width: 100, sorter: (a: any, b: any) => a.arp_hosts - b.arp_hosts },
    { title: '接口地址', dataIndex: 'interface_addresses', width: 90 },
    { title: '地址容量', dataIndex: 'capacity', width: 100 },
    { title: '关联网元', dataIndex: 'device_ids', width: 120, render: (ids: number[]) => ids?.length ? ids.join('、') : '—' },
    { title: '重叠网段 / 样例接口', key: 'evidence', render: (_: any, row: any) => (
      <Space size={4} wrap>
        {(row.overlap_cidrs || []).map((cidr: string) => <Tag key={cidr} color="orange">{cidr}</Tag>)}
        {row.sample_interface_ip && <Text type="secondary">{row.sample_interface_ip}</Text>}
      </Space>
    ) },
  ];

  return (
    <Card className="inner-card" size="small" title="NMS 网段发现（LibreNMS 只读）" extra={
      <Space wrap size={8}>
        <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load(true)}>重新发现</Button>
        <Button icon={<SyncOutlined />} loading={backfillBusy} onClick={() => void runBackfill()}>ARP 回填 MAC</Button>
        <Button type="primary" disabled={!selected.length} onClick={() => setModalOpen(true)}>导入选中网段{selected.length ? ` (${selected.length})` : ''}</Button>
      </Space>
    }>
      <Alert
        style={{ marginBottom: 12 }}
        type="info"
        showIcon
        message="仅作发现与证据补全，不改写 IPAM 人工台账"
        description="网段来自 LibreNMS 设备接口聚合，包含回环/互联/公网等噪声；请先核对 ARP 活跃度后人工确认导入。ARP 回填只补空 MAC 与可用地址占用，不覆盖已有使用人、备注或人工 MAC。"
      />
      {error && <Alert style={{ marginBottom: 12 }} type="error" showIcon title="无法读取 NMS 网段发现" description={error} action={<Button size="small" onClick={() => void load(true)}>重试</Button>} />}
      {data && (
        <Space wrap size={8} style={{ marginBottom: 12 }}>
          <Tag color="blue">NMS 网段 {summary.nms_total ?? 0}</Tag>
          <Tag color="green">已匹配 {summary.matched ?? 0}</Tag>
          <Tag color="cyan">待导入 {summary.new ?? 0}</Tag>
          <Tag>需过滤 {summary.filtered ?? 0}</Tag>
          <Tag>仅 IPAM 规划 {summary.ipam_only ?? 0}</Tag>
          <Tag>ARP 可补 MAC {summary.arp_fillable ?? 0}</Tag>
          <Tag>ARP 活跃未登记 {summary.arp_unallocated ?? 0}</Tag>
          <Text type="secondary">
            {data.source?.cached ? '缓存快照' : '实时拉取'} · {data.source?.fetched_at || ''}
          </Text>
        </Space>
      )}
      {Array.isArray(data?.ipam_only) && data.ipam_only.length > 0 && (
        <div style={{ marginBottom: 12 }}>
          <Text type="secondary" style={{ marginRight: 8 }}>仅 IPAM 规划（NMS 未见）：</Text>
          {data.ipam_only.map((item: any) => (
            <Tag key={item.cidr} color="purple">{item.cidr}{networks.find((n) => n.cidr === item.cidr)?.name ? ` ${networks.find((n) => n.cidr === item.cidr)?.name}` : ''}</Tag>
          ))}
        </div>
      )}
      <Space wrap style={{ marginBottom: 12 }} size={8}>
        <Segmented
          value={statusFilter}
          onChange={(value) => setStatusFilter(String(value))}
          options={[
            { label: `全部 (${summary.nms_total ?? 0})`, value: 'all' },
            { label: `待导入 (${summary.new ?? 0})`, value: 'new' },
            { label: `已匹配 (${summary.matched ?? 0})`, value: 'matched' },
            { label: `需过滤 (${summary.filtered ?? 0})`, value: 'filtered' },
          ]}
        />
        <Input.Search allowClear value={search} onChange={(event) => setSearch(event.target.value)} placeholder="按 CIDR 筛选" style={{ width: 220 }} />
      </Space>
      <DataTable
        rowKey="cidr"
        loading={loading}
        dataSource={items}
        columns={columns}
        rowSelection={{
          selectedRowKeys: selected,
          onChange: (keys: any[]) => setSelected(keys.map(String)),
          getCheckboxProps: (record: any) => ({ disabled: record.status !== 'new' }),
        }}
        pagination={{ pageSize: 20, showSizeChanger: true, showTotal: true, resetKey: `${statusFilter}|${search}` }}
      />
      <Modal
        title={`确认导入 ${selected.length} 个 NMS 发现网段`}
        open={modalOpen}
        confirmLoading={saving}
        onCancel={() => setModalOpen(false)}
        onOk={() => void submitImport()}
        okText="确认导入并回填 ARP"
      >
        <Alert style={{ marginBottom: 12 }} type="warning" showIcon message="导入将按 IPAM 上限展开地址池（单网段最多 4094 条），仅导入未与现有网段重叠的候选。" />
        <Space direction="vertical" style={{ width: '100%' }} size={8}>
          <Input addonBefore="名称前缀" value={form.name_prefix} onChange={(event) => setForm({ ...form, name_prefix: event.target.value })} maxLength={96} />
          <Input addonBefore="站点" value={form.site} onChange={(event) => setForm({ ...form, site: event.target.value })} maxLength={128} />
          <Input addonBefore="VLAN" value={form.vlan} onChange={(event) => setForm({ ...form, vlan: event.target.value })} maxLength={64} />
          <div>
            <Text type="secondary" style={{ display: 'block', marginBottom: 4 }}>备注</Text>
            <Input.TextArea value={form.description} onChange={(event) => setForm({ ...form, description: event.target.value })} maxLength={500} rows={2} />
          </div>
        </Space>
      </Modal>
    </Card>
  );
}
