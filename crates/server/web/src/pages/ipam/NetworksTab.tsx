import { useMemo, useState } from 'react';
import { Alert, Button, Card, Input, InputNumber, Modal, Progress, Space, Tag, Typography } from 'antd';
import { CalculatorOutlined, CopyOutlined, PlusOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText } from '../../lib/api';
import { copyText } from '../../lib/clipboard';
import { Toast } from '../../lib/toast';
import { formatPercent } from '../../lib/format';
import type { IpamNetwork, IpamOverlap, IpamThreshold } from './types';
import { RELATIONSHIP_LABEL, usagePercent } from './types';

const { Text } = Typography;

interface NetworksTabProps {
  api: (path: string, options?: any) => Promise<any>;
  networks: IpamNetwork[];
  thresholds: IpamThreshold[];
  overlaps: IpamOverlap[];
  onChanged: () => void;
  onOpenAddresses: (networkId: number) => void;
  onScan: (networkId: number, maxHosts: number) => Promise<boolean>;
  scanSaving: boolean;
}

const EMPTY_FORM = { cidr: '', name: '', site: '', vlan: '', description: '' };

export default function NetworksTab({ api, networks, thresholds, overlaps, onChanged, onOpenAddresses, onScan, scanSaving }: NetworksTabProps) {
  const [saving, setSaving] = useState(false);
  const [modal, setModal] = useState<{ mode: 'create' | 'edit'; network?: IpamNetwork } | null>(null);
  const [form, setForm] = useState(EMPTY_FORM);
  const [thresholdModal, setThresholdModal] = useState<{ network: IpamNetwork; value: number | null } | null>(null);
  const [subnetOpen, setSubnetOpen] = useState(false);
  const [subnetCidr, setSubnetCidr] = useState('');
  const [subnetMode, setSubnetMode] = useState<'prefix' | 'count'>('prefix');
  const [subnetValue, setSubnetValue] = useState<number | null>(24);
  const [subnetResult, setSubnetResult] = useState<any>(null);
  const [subnetError, setSubnetError] = useState('');
  const [subnetLoading, setSubnetLoading] = useState(false);

  const thresholdMap = useMemo(() => new Map(thresholds.map((item) => [item.network_id, item.threshold])), [thresholds]);

  function openCreate() {
    setForm(EMPTY_FORM);
    setModal({ mode: 'create' });
  }
  function openEdit(network: IpamNetwork) {
    setForm({
      cidr: network.cidr || '',
      name: network.name || '',
      site: network.site || '',
      vlan: network.vlan || '',
      description: network.description || '',
    });
    setModal({ mode: 'edit', network });
  }
  async function saveNetwork() {
    if (!modal) return;
    if (!form.cidr.trim()) { Toast.warning({ content: '请输入网段 CIDR，例如 10.100.20.0/23' }); return; }
    setSaving(true);
    try {
      if (modal.mode === 'create') {
        const result = await api('/api/admin/ipam/networks', { method: 'POST', json: form });
        if (Array.isArray(result?.overlaps) && result.overlaps.length) {
          Toast.warning({ content: `网段已创建，但与现有网段重叠：${result.overlaps.join('、')}` });
        } else {
          Toast.success({ content: `网段已创建，生成 ${result?.hosts_created ?? 0} 个地址${result?.truncated ? '（超过上限已截断）' : ''}` });
        }
      } else {
        await api(`/api/admin/ipam/networks/${modal.network!.id}`, { method: 'PUT', json: form });
        Toast.success({ content: '网段信息已更新' });
      }
      setModal(null);
      onChanged();
    } catch (error) {
      Toast.error({ content: errorText(error) });
    } finally {
      setSaving(false);
    }
  }
  function removeNetwork(network: IpamNetwork) {
    Modal.confirm({
      title: `删除网段 ${network.cidr}`,
      content: `将同时删除该网段的 ${network.total} 条地址记录和定时探测计划，且不可恢复。`,
      okText: '删除',
      okButtonProps: { danger: true },
      cancelText: '取消',
      onOk: async () => {
        try {
          await api(`/api/admin/ipam/networks/${network.id}`, { method: 'DELETE' });
          Toast.success({ content: '网段已删除' });
          onChanged();
        } catch (error) {
          Toast.error({ content: errorText(error) });
        }
      },
    });
  }
  async function saveThreshold() {
    if (!thresholdModal) return;
    const value = Number(thresholdModal.value);
    if (!Number.isFinite(value) || value < 1 || value > 100) { Toast.warning({ content: '阈值必须在 1 到 100 之间' }); return; }
    setSaving(true);
    try {
      await api('/api/admin/ipam/thresholds', { method: 'POST', json: { network_id: thresholdModal.network.id, threshold: Math.round(value) } });
      Toast.success({ content: `已将 ${thresholdModal.network.cidr} 的容量阈值设为 ${Math.round(value)}%` });
      setThresholdModal(null);
      onChanged();
    } catch (error) {
      Toast.error({ content: errorText(error) });
    } finally {
      setSaving(false);
    }
  }
  function confirmScan(network: IpamNetwork) {
    const maxHosts = Math.min(1024, Math.max(1, network.total || 1024));
    Modal.confirm({
      title: `立即探测 ${network.cidr}`,
      content: `将按地址顺序探测最多 ${maxHosts} 个地址（ARP / Ping / 常用 TCP 端口）。在线且原为“可用”的地址会自动标记为“已分配”，任务最长运行 150 秒。`,
      okText: '开始探测',
      cancelText: '取消',
      onOk: () => { void onScan(network.id, maxHosts); },
    });
  }
  async function calculateSubnet() {
    if (!subnetCidr.trim()) { Toast.warning({ content: '请输入待划分的 CIDR，例如 192.168.1.0/24' }); return; }
    if (!subnetValue || subnetValue < 1) { Toast.warning({ content: '请输入有效的新前缀长度或子网数量' }); return; }
    setSubnetLoading(true);
    setSubnetError('');
    try {
      const body = subnetMode === 'prefix'
        ? { cidr: subnetCidr.trim(), new_prefix: Math.round(subnetValue) }
        : { cidr: subnetCidr.trim(), count: Math.round(subnetValue) };
      const result = await api('/api/admin/ipam/tools/subnet', { method: 'POST', json: body });
      setSubnetResult(result);
    } catch (error) {
      setSubnetResult(null);
      setSubnetError(errorText(error));
    } finally {
      setSubnetLoading(false);
    }
  }
  async function copySubnets() {
    const text = (subnetResult?.subnets || []).join('\n');
    if (!text) return;
    try { await copyText(text); Toast.success({ content: '已复制子网清单' }); }
    catch { Toast.warning({ content: '浏览器未允许复制，请手动选中复制' }); }
  }

  const columns = [
    {
      title: '网段',
      width: 220,
      render: (_: unknown, row: IpamNetwork) => (
        <div>
          <b>{row.cidr}</b>
          {row.name && <div><Text type="secondary">{row.name}</Text></div>}
        </div>
      ),
    },
    {
      title: '站点 / VLAN',
      width: 170,
      render: (_: unknown, row: IpamNetwork) => (
        <div>
          <div>{row.site || '—'}</div>
          {row.vlan && <Text type="secondary">VLAN {row.vlan}</Text>}
        </div>
      ),
    },
    { title: '地址数', dataIndex: 'total', width: 90 },
    { title: '已使用', dataIndex: 'used', width: 90 },
    {
      title: '使用率',
      width: 210,
      render: (_: unknown, row: IpamNetwork) => {
        const percent = usagePercent(row.used, row.total);
        const threshold = thresholdMap.get(row.id) ?? 80;
        return (
          <div className="ipam-usage">
            <Progress percent={percent} size="small" showInfo={false} status={percent >= 100 ? 'exception' : percent >= threshold ? 'active' : 'normal'} />
            <span>{formatPercent(percent)}</span>
            {percent >= threshold && <Tag color={percent >= 100 ? 'red' : 'orange'}>告警</Tag>}
          </div>
        );
      },
    },
    { title: '隔离', dataIndex: 'quarantine', width: 70 },
    { title: '容量阈值', width: 100, render: (_: unknown, row: IpamNetwork) => `${thresholdMap.get(row.id) ?? 80}%` },
    {
      title: '操作',
      width: 280,
      render: (_: unknown, row: IpamNetwork) => (
        <Space size={4} wrap>
          <Button size="small" onClick={() => onOpenAddresses(row.id)}>查看地址</Button>
          <Button size="small" loading={scanSaving} onClick={() => confirmScan(row)}>探测</Button>
          <Button size="small" onClick={() => openEdit(row)}>编辑</Button>
          <Button size="small" onClick={() => setThresholdModal({ network: row, value: thresholdMap.get(row.id) ?? 80 })}>阈值</Button>
          <Button size="small" danger onClick={() => removeNetwork(row)}>删除</Button>
        </Space>
      ),
    },
  ];

  return (
    <>
      {overlaps.length > 0 && (
        <Alert
          style={{ marginBottom: 8 }}
          type="warning"
          showIcon
          title={`存在 ${overlaps.length} 组网段重叠`}
          description={
            <Space wrap size={4}>
              {overlaps.map((item) => (
                <Tag key={`${item.a_id}-${item.b_id}`} color="orange">
                  {item.a} {RELATIONSHIP_LABEL[item.relationship] || item.relationship} {item.b}
                </Tag>
              ))}
            </Space>
          }
        />
      )}
      <Card
        className="inner-card"
        title="网段列表"
        extra={
          <Space wrap size={8}>
            <Button size="small" icon={<CalculatorOutlined />} onClick={() => { setSubnetOpen(true); setSubnetError(''); setSubnetResult(null); }}>子网计算器</Button>
            <Button size="small" type="primary" icon={<PlusOutlined />} onClick={openCreate}>新建网段</Button>
          </Space>
        }
      >
        <Text type="secondary">新建网段会按 CIDR 生成最多 4094 个主机地址；跨网段重复地址会在总览中提示冲突。</Text>
        <DataTable
          columns={columns}
          dataSource={networks}
          rowKey="id"
          pagination={false}
          scroll={{ x: 1300 }}
          empty="尚未创建网段"
        />
      </Card>
      <Modal
        title={modal?.mode === 'edit' ? `编辑网段 · ${modal.network?.cidr || ''}` : '新建网段'}
        open={!!modal}
        onCancel={() => setModal(null)}
        onOk={() => void saveNetwork()}
        okText="保存"
        cancelText="取消"
        confirmLoading={saving}
        width="min(600px, calc(100vw - 32px))"
        destroyOnHidden
      >
        <div className="ipam-form-grid">
          <div className="field-stack">
            <label htmlFor="ipam-network-cidr">网段 CIDR <span>例如 10.100.20.0/23</span></label>
            <Input id="ipam-network-cidr" value={form.cidr} disabled={modal?.mode === 'edit'} onChange={(event) => setForm((prev) => ({ ...prev, cidr: event.target.value }))} placeholder="10.100.20.0/23" />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-network-name">名称</label>
            <Input id="ipam-network-name" value={form.name} onChange={(event) => setForm((prev) => ({ ...prev, name: event.target.value }))} placeholder="例如：办公网段" maxLength={128} />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-network-site">站点</label>
            <Input id="ipam-network-site" value={form.site} onChange={(event) => setForm((prev) => ({ ...prev, site: event.target.value }))} placeholder="例如：HQ" maxLength={128} />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-network-vlan">VLAN</label>
            <Input id="ipam-network-vlan" value={form.vlan} onChange={(event) => setForm((prev) => ({ ...prev, vlan: event.target.value }))} placeholder="例如：20" maxLength={64} />
          </div>
          <div className="field-stack ipam-span-2">
            <label htmlFor="ipam-network-desc">描述</label>
            <Input id="ipam-network-desc" value={form.description} onChange={(event) => setForm((prev) => ({ ...prev, description: event.target.value }))} placeholder="用途、负责人等说明" maxLength={500} />
          </div>
        </div>
        {modal?.mode === 'edit' && <Text type="secondary">CIDR 创建后不可修改；如需调整地址范围，请新建网段后迁移地址并删除旧网段。</Text>}
      </Modal>
      <Modal
        title={`容量阈值 · ${thresholdModal?.network.cidr || ''}`}
        open={!!thresholdModal}
        onCancel={() => setThresholdModal(null)}
        onOk={() => void saveThreshold()}
        okText="保存阈值"
        cancelText="取消"
        confirmLoading={saving}
        width="min(440px, calc(100vw - 32px))"
        destroyOnHidden
      >
        <div className="field-stack">
          <label htmlFor="ipam-threshold">告警阈值（使用率 %）</label>
          <InputNumber
            id="ipam-threshold"
            min={1}
            max={100}
            value={thresholdModal?.value}
            onChange={(value) => setThresholdModal((prev) => (prev ? { ...prev, value: value as number | null } : prev))}
            style={{ width: '100%' }}
          />
          <Text type="secondary">已使用（已分配 + 预留）占地址总数的比例达到该阈值时，在总览显示容量告警。</Text>
        </div>
      </Modal>
      <Modal
        title="子网计算器"
        open={subnetOpen}
        onCancel={() => setSubnetOpen(false)}
        footer={<Button onClick={() => setSubnetOpen(false)}>关闭</Button>}
        width="min(720px, calc(100vw - 32px))"
        destroyOnHidden
      >
        <div className="ipam-form-grid">
          <div className="field-stack">
            <label htmlFor="ipam-subnet-cidr">父网段 CIDR</label>
            <Input id="ipam-subnet-cidr" value={subnetCidr} onChange={(event) => setSubnetCidr(event.target.value)} placeholder="192.168.1.0/24" />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-subnet-mode">划分方式</label>
            <div className="ipam-inline">
              <Button size="small" type={subnetMode === 'prefix' ? 'primary' : 'default'} onClick={() => { setSubnetMode('prefix'); setSubnetValue(26); }}>按新前缀</Button>
              <Button size="small" type={subnetMode === 'count' ? 'primary' : 'default'} onClick={() => { setSubnetMode('count'); setSubnetValue(4); }}>按子网数量</Button>
              <InputNumber
                aria-label={subnetMode === 'prefix' ? '新前缀长度' : '子网数量'}
                min={1}
                max={subnetMode === 'prefix' ? 128 : 256}
                value={subnetValue}
                onChange={(value) => setSubnetValue(value as number | null)}
                style={{ width: 110 }}
              />
            </div>
          </div>
        </div>
        <Space wrap style={{ marginTop: 8 }}>
          <Button type="primary" loading={subnetLoading} onClick={() => void calculateSubnet()}>计算</Button>
          <Text type="secondary">最多返回 256 个子网</Text>
        </Space>
        {subnetError && <Alert style={{ marginTop: 8 }} type="error" showIcon title="无法计算" description={subnetError} />}
        {subnetResult && (
          <>
            <div className="ipam-subnet-head">
              <Text>
                {subnetResult.parent} → 新前缀 /{subnetResult.new_prefix}，共 {subnetResult.count} 个子网
              </Text>
              <Button size="small" icon={<CopyOutlined />} onClick={() => void copySubnets()}>复制全部</Button>
            </div>
            <div className="ipam-subnet-result">
              {(subnetResult.subnets || []).map((item: string) => <code key={item}>{item}</code>)}
            </div>
          </>
        )}
      </Modal>
    </>
  );
}
