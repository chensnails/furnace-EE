import { useEffect, useMemo, useState } from 'react';
import { Alert, Button, Card, Checkbox, Input, Modal, Select, Space, Tag, Tooltip, Typography } from 'antd';
import { DownloadOutlined, EnvironmentOutlined, PlusOutlined, SearchOutlined, UploadOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { credentialsRead, errorText, isAbortError } from '../../lib/api';
import { Toast } from '../../lib/toast';
import { PAGE_SIZE_OPTIONS } from '../../lib/constants';
import { humanTime } from '../../lib/format';
import { linkStateMeta } from '../../lib/linkage';
import type { DeviceLite, IpamAddress, IpamConflict, IpamNetwork } from './types';
import { BINDING_SOURCE_LABEL, importReasonLabel, methodLabel, STATUS_OPTIONS, statusMeta } from './types';

const { Text } = Typography;
const { TextArea } = Input;

interface AddressesTabProps {
  api: (path: string, options?: any) => Promise<any>;
  networks: IpamNetwork[];
  networkId: string;
  onNetworkChange: (value: string) => void;
  version: number;
  conflicts: IpamConflict[];
  findDevice: (address: string, mac?: string) => DeviceLite | undefined;
  onOpenDevice?: (clientId: string) => void;
  /** 跳转到 NMS 接入定位页并预填该 IP */
  onOpenAccess?: (address: string) => void;
  /** 来自 URL 深链的搜索词（GlobalSearch 或设备详情跳转） */
  search?: string;
  onChanged: () => void;
}

export default function AddressesTab({
  api,
  networks,
  networkId,
  onNetworkChange,
  version,
  conflicts,
  findDevice,
  onOpenDevice,
  onOpenAccess,
  search: externalSearch,
  onChanged,
}: AddressesTabProps) {
  const [statusFilter, setStatusFilter] = useState('all');
  const [searchInput, setSearchInput] = useState(externalSearch || '');
  const [search, setSearch] = useState((externalSearch || '').trim());
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [data, setData] = useState<{ items: IpamAddress[]; total: number }>({ items: [], total: 0 });
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [reload, setReload] = useState(0);
  const [selected, setSelected] = useState<number[]>([]);
  const [bulkStatus, setBulkStatus] = useState('allocated');
  const [saving, setSaving] = useState(false);
  const [exporting, setExporting] = useState(false);

  const [modal, setModal] = useState<{ mode: 'create' | 'edit'; row?: IpamAddress } | null>(null);
  const [form, setForm] = useState<any>({ address: '', network_id: undefined, status: 'allocated', hostname: '', owner: '', mac: '', notes: '' });

  const [importOpen, setImportOpen] = useState(false);
  const [importForm, setImportForm] = useState<any>({ network_id: undefined, status: 'available', overwrite: false, content: '' });
  const [importResult, setImportResult] = useState<any>(null);
  const [importing, setImporting] = useState(false);

  const conflictSet = useMemo(() => new Set((conflicts || []).map((item) => item.address)), [conflicts]);
  const networkOptions = useMemo(
    () => [
      { value: 'all', label: '全部网段' },
      ...networks.map((item) => ({ value: String(item.id), label: `${item.cidr}${item.name ? ` · ${item.name}` : ''}` })),
    ],
    [networks],
  );

  // 深链搜索词变化时立即生效（无需等待输入防抖）；内部输入变化不会回写该值。
  const linkedSearch = (externalSearch || '').trim();
  useEffect(() => {
    setSearchInput(linkedSearch);
    setSearch(linkedSearch);
  }, [linkedSearch]);

  useEffect(() => {
    const timer = window.setTimeout(() => setSearch(searchInput.trim()), 300);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  useEffect(() => {
    setPage(1);
  }, [networkId, statusFilter, search]);

  useEffect(() => {
    const controller = new AbortController();
    let alive = true;
    setLoading(true);
    const params = new URLSearchParams();
    if (networkId !== 'all') params.set('network_id', networkId);
    if (statusFilter !== 'all') params.set('status', statusFilter);
    if (search) params.set('search', search);
    params.set('limit', String(pageSize));
    params.set('offset', String((page - 1) * pageSize));
    api(`/api/admin/ipam/addresses?${params.toString()}`, { signal: controller.signal })
      .then((result) => {
        if (!alive) return;
        const items = Array.isArray(result?.items) ? result.items : [];
        const total = Number(result?.total) || 0;
        setData({ items, total });
        setError('');
        if (items.length === 0 && total > 0 && page > 1) setPage(1);
      })
      .catch((reason) => {
        if (alive && !isAbortError(reason)) setError(errorText(reason));
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
      controller.abort();
    };
  }, [api, networkId, statusFilter, search, page, pageSize, version, reload]);

  useEffect(() => {
    setSelected([]);
  }, [networkId, statusFilter, search, page, pageSize, version]);

  function openCreate() {
    setForm({
      address: '',
      network_id: networkId !== 'all' ? Number(networkId) : networks[0]?.id,
      status: 'allocated',
      hostname: '',
      owner: '',
      mac: '',
      notes: '',
    });
    setModal({ mode: 'create' });
  }
  function openEdit(row: IpamAddress) {
    setForm({
      address: row.address,
      network_id: row.network_id,
      status: row.status,
      hostname: row.hostname || '',
      owner: row.owner || '',
      mac: row.mac || '',
      notes: row.notes || '',
    });
    setModal({ mode: 'edit', row });
  }
  async function saveAddress() {
    if (!modal) return;
    if (modal.mode === 'create') {
      if (!form.network_id) { Toast.warning({ content: '请选择所属网段' }); return; }
      if (!String(form.address || '').trim()) { Toast.warning({ content: '请输入 IP 地址' }); return; }
    }
    setSaving(true);
    try {
      if (modal.mode === 'create') {
        const address = String(form.address).trim();
        await api('/api/admin/ipam/addresses', {
          method: 'POST',
          json: {
            address,
            network_id: Number(form.network_id),
            status: form.status,
            hostname: form.hostname,
            owner: form.owner,
            notes: form.notes,
            mac: form.mac,
          },
        });
        Toast.success({ content: `已新增地址 ${address}` });
      } else {
        await api(`/api/admin/ipam/addresses/${modal.row!.id}`, {
          method: 'PUT',
          json: {
            status: form.status,
            hostname: form.hostname,
            owner: form.owner,
            notes: form.notes,
            mac: form.mac,
          },
        });
        Toast.success({ content: `已更新地址 ${modal.row!.address}` });
      }
      setModal(null);
      onChanged();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSaving(false);
    }
  }
  function confirmBulk() {
    if (!selected.length) return;
    const targetLabel = statusMeta(bulkStatus).label;
    Modal.confirm({
      title: `批量修改 ${selected.length} 条地址`,
      content: `确定把选中的 ${selected.length} 条地址状态改为“${targetLabel}”吗？`,
      okText: '确认修改',
      cancelText: '取消',
      onOk: async () => {
        setSaving(true);
        try {
          const result = await api('/api/admin/ipam/addresses/bulk', {
            method: 'POST',
            json: { ids: selected.map(Number), status: bulkStatus },
          });
          Toast.success({ content: `已更新 ${result?.updated ?? selected.length} 条地址` });
          setSelected([]);
          onChanged();
        } catch (reason) {
          Toast.error({ content: errorText(reason) });
        } finally {
          setSaving(false);
        }
      },
    });
  }
  function openImport() {
    setImportForm({
      network_id: networkId !== 'all' ? Number(networkId) : networks[0]?.id,
      status: 'available',
      overwrite: false,
      content: '',
    });
    setImportResult(null);
    setImportOpen(true);
  }
  async function submitImport() {
    if (!importForm.network_id) { Toast.warning({ content: '请选择导入目标网段' }); return; }
    if (!String(importForm.content || '').trim()) { Toast.warning({ content: '请粘贴或输入要导入的内容' }); return; }
    setImporting(true);
    try {
      const result = await api('/api/admin/ipam/addresses/import', {
        method: 'POST',
        json: {
          network_id: Number(importForm.network_id),
          status: importForm.status,
          overwrite: Boolean(importForm.overwrite),
          content: importForm.content,
        },
      });
      setImportResult(result);
      Toast.success({ content: `导入完成：新增 ${result?.added ?? 0}，跳过 ${result?.skipped ?? 0}，无效 ${result?.invalid ?? 0}` });
      onChanged();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setImporting(false);
    }
  }
  async function exportCsv() {
    const credentials = credentialsRead();
    if (!credentials) { Toast.error({ content: '登录状态已失效，请重新登录' }); return; }
    const params = new URLSearchParams();
    if (networkId !== 'all') params.set('network_id', networkId);
    if (statusFilter !== 'all') params.set('status', statusFilter);
    if (search) params.set('search', search);
    setExporting(true);
    try {
      const response = await fetch(`/api/admin/ipam/addresses/export.csv?${params.toString()}`, {
        headers: { Authorization: `Basic ${credentials}` },
        cache: 'no-store',
      });
      if (!response.ok) {
        let message = `导出失败（HTTP ${response.status}）`;
        try {
          const body = await response.json();
          if (body?.error) message = body.error;
        } catch { /* 忽略非 JSON 错误体 */ }
        throw new Error(response.status === 401 ? '登录已失效，请重新登录' : message);
      }
      const blob = await response.blob();
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = `ip-addresses-${new Date().toISOString().slice(0, 10)}.csv`;
      anchor.click();
      URL.revokeObjectURL(url);
      Toast.success({ content: '已导出当前筛选条件下的地址清单' });
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setExporting(false);
    }
  }

  const columns = [
    {
      title: 'IP 地址',
      width: 180,
      render: (_: unknown, row: IpamAddress) => (
        <Space size={2} wrap>
          <Text copyable={{ text: row.address }}>{row.address}</Text>
          {onOpenAccess && (
            <Tooltip title="查看接入端口">
              <Button
                type="link"
                size="small"
                aria-label={`查看 ${row.address} 的接入端口`}
                icon={<EnvironmentOutlined />}
                onClick={() => onOpenAccess(row.address)}
              />
            </Tooltip>
          )}
          {conflictSet.has(row.address) && <Tag color="red">冲突</Tag>}
        </Space>
      ),
    },
    { title: '网段', dataIndex: 'network', width: 140, render: (value: string) => value || '—' },
    { title: '状态', dataIndex: 'status', width: 90, render: (value: string) => { const meta = statusMeta(value); return <Tag color={meta.color}>{meta.label}</Tag>; } },
    { title: '主机名', dataIndex: 'hostname', width: 140, render: (value: string) => value || '—' },
    { title: '使用人', dataIndex: 'owner', width: 100, render: (value: string) => value || '—' },
    { title: 'MAC 地址', dataIndex: 'mac', width: 160, render: (value: string) => value || '—' },
    { title: '探测方式', dataIndex: 'probe_method', width: 95, render: (value: string) => methodLabel(value) },
    {
      title: '关联设备',
      width: 230,
      render: (_: unknown, row: IpamAddress) => {
        const link = row.link;
        if (link?.client_id) {
          const meta = [
            link.asset_user ? `使用人 ${link.asset_user}` : '',
            link.asset_code ? `资产 ${link.asset_code}` : '',
            BINDING_SOURCE_LABEL[link.source || ''] || link.source || '',
            link.last_seen ? humanTime(link.last_seen) : '',
          ].filter(Boolean).join(' · ');
          return (
            <div className="ipam-link-cell">
              <span className="ipam-link-head">
                <Button type="link" size="small" className="ipam-device-link" onClick={() => onOpenDevice?.(link.client_id)}>
                  {link.device_name || link.client_id}
                </Button>
                <Tag color={link.online ? 'green' : 'default'}>{link.online ? '在线' : '离线'}</Tag>
                {link.state && link.state !== 'active' && (
                  <Tag color={linkStateMeta(link.state).color}>{linkStateMeta(link.state).label}</Tag>
                )}
                {link.virtual && <Tag color="purple">虚拟网卡</Tag>}
              </span>
              {meta && <Text type="secondary" className="ipam-link-meta" title={meta}>{meta}</Text>}
            </div>
          );
        }
        const device = findDevice(row.address, row.mac);
        if (!device) return <Text type="secondary">—</Text>;
        return (
          <Button type="link" size="small" className="ipam-device-link" onClick={() => onOpenDevice?.(device.client_id)}>
            {device.note || device.hostname || device.client_id}
          </Button>
        );
      },
    },
    { title: '更新时间', dataIndex: 'updated_at', width: 165, render: humanTime },
    {
      title: '操作',
      width: 70,
      fixed: 'right' as const,
      render: (_: unknown, row: IpamAddress) => <Button size="small" type="link" onClick={() => openEdit(row)}>编辑</Button>,
    },
  ];

  return (
    <Card
      className="inner-card"
      title="IP 地址清单"
      extra={<Text type="secondary">共 {data.total} 条</Text>}
    >
      <div className="ipam-toolbar">
        <Input
          aria-label="搜索 IP、主机名、使用人或 MAC"
          allowClear
          prefix={<SearchOutlined />}
          placeholder="搜索 IP、主机名、使用人或 MAC"
          value={searchInput}
          onChange={(event) => setSearchInput(event.target.value)}
        />
        <Select
          aria-label="按网段筛选"
          value={networkId}
          onChange={onNetworkChange}
          options={networkOptions}
          showSearch
          optionFilterProp="label"
          style={{ minWidth: 210 }}
        />
        <Select
          aria-label="按状态筛选"
          value={statusFilter}
          onChange={setStatusFilter}
          options={[{ value: 'all', label: '全部状态' }, ...STATUS_OPTIONS]}
          style={{ minWidth: 130 }}
        />
      </div>
      <Space wrap style={{ marginBottom: 8 }}>
        <Button type="primary" icon={<PlusOutlined />} onClick={openCreate}>新增地址</Button>
        <Button icon={<UploadOutlined />} onClick={openImport}>导入 CSV</Button>
        <Button icon={<DownloadOutlined />} loading={exporting} onClick={() => void exportCsv()}>导出 CSV</Button>
        {selected.length > 0 && (
          <>
            <Select aria-label="批量目标状态" value={bulkStatus} onChange={setBulkStatus} options={STATUS_OPTIONS} style={{ width: 110 }} />
            <Button loading={saving} onClick={confirmBulk}>批量修改状态（{selected.length}）</Button>
            <Button type="link" onClick={() => setSelected([])}>取消选择</Button>
          </>
        )}
        <Text type="secondary">已选 {selected.length} 条</Text>
      </Space>
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取 IP 地址"
          description={error}
          action={<Button size="small" onClick={() => setReload((value) => value + 1)}>重试</Button>}
        />
      )}
      <DataTable
        loading={loading}
        columns={columns}
        dataSource={data.items}
        rowKey="id"
        scroll={{ x: 1460 }}
        rowSelection={{
          selectedRowKeys: selected,
          onChange: (keys: any[]) => setSelected(keys.map(Number)),
        }}
        pagination={{
          current: page,
          pageSize,
          total: data.total,
          showTotal: true,
          showSizeChanger: true,
          pageSizeOpts: PAGE_SIZE_OPTIONS,
          onChange: (nextPage: number, nextPageSize: number) => {
            if (nextPageSize !== pageSize) {
              setPageSize(nextPageSize);
              setPage(1);
            } else {
              setPage(nextPage);
            }
          },
        }}
        empty="没有符合条件的 IP 地址"
      />
      <Modal
        title={modal?.mode === 'edit' ? `编辑地址 · ${modal.row?.address || ''}` : '新增 IP 地址'}
        open={!!modal}
        onCancel={() => setModal(null)}
        onOk={() => void saveAddress()}
        okText="保存"
        cancelText="取消"
        confirmLoading={saving}
        width="min(620px, calc(100vw - 32px))"
        destroyOnHidden
      >
        <div className="ipam-form-grid">
          {modal?.mode === 'edit' ? (
            <>
              <div className="field-stack">
                <label>IP 地址</label>
                <Text strong>{modal.row?.address}</Text>
              </div>
              <div className="field-stack">
                <label>所属网段</label>
                <Text>{modal.row?.network || '—'}</Text>
              </div>
            </>
          ) : (
            <>
              <div className="field-stack">
                <label htmlFor="ipam-address-network">所属网段</label>
                <Select
                  id="ipam-address-network"
                  className="full-select"
                  value={form.network_id}
                  onChange={(value) => setForm((prev: any) => ({ ...prev, network_id: value }))}
                  options={networks.map((item) => ({ value: item.id, label: `${item.cidr}${item.name ? ` · ${item.name}` : ''}` }))}
                  placeholder="选择网段"
                />
              </div>
              <div className="field-stack">
                <label htmlFor="ipam-address-ip">IP 地址</label>
                <Input id="ipam-address-ip" value={form.address} onChange={(event) => setForm((prev: any) => ({ ...prev, address: event.target.value }))} placeholder="例如：10.100.20.15" />
              </div>
            </>
          )}
          <div className="field-stack">
            <label htmlFor="ipam-address-status">状态</label>
            <Select
              id="ipam-address-status"
              className="full-select"
              value={form.status}
              onChange={(value) => setForm((prev: any) => ({ ...prev, status: value }))}
              options={STATUS_OPTIONS}
            />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-address-hostname">主机名</label>
            <Input id="ipam-address-hostname" value={form.hostname} onChange={(event) => setForm((prev: any) => ({ ...prev, hostname: event.target.value }))} maxLength={256} />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-address-owner">使用人</label>
            <Input id="ipam-address-owner" value={form.owner} onChange={(event) => setForm((prev: any) => ({ ...prev, owner: event.target.value }))} maxLength={128} />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-address-mac">MAC 地址</label>
            <Input id="ipam-address-mac" value={form.mac} onChange={(event) => setForm((prev: any) => ({ ...prev, mac: event.target.value }))} placeholder="例如：00:1a:2b:3c:4d:5e" maxLength={32} />
          </div>
          <div className="field-stack ipam-span-2">
            <label htmlFor="ipam-address-notes">备注</label>
            <TextArea id="ipam-address-notes" rows={2} value={form.notes} onChange={(event) => setForm((prev: any) => ({ ...prev, notes: event.target.value }))} maxLength={1000} />
          </div>
        </div>
      </Modal>
      <Modal
        title="导入 IP 地址"
        open={importOpen}
        onCancel={() => setImportOpen(false)}
        footer={
          <Space>
            <Button onClick={() => setImportOpen(false)}>关闭</Button>
            <Button type="primary" loading={importing} onClick={() => void submitImport()}>开始导入</Button>
          </Space>
        }
        width="min(680px, calc(100vw - 32px))"
        destroyOnHidden
      >
        <div className="ipam-form-grid">
          <div className="field-stack">
            <label htmlFor="ipam-import-network">目标网段</label>
            <Select
              id="ipam-import-network"
              className="full-select"
              value={importForm.network_id}
              onChange={(value) => setImportForm((prev: any) => ({ ...prev, network_id: value }))}
              options={networks.map((item) => ({ value: item.id, label: `${item.cidr}${item.name ? ` · ${item.name}` : ''}` }))}
              placeholder="选择网段"
            />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-import-status">默认状态</label>
            <Select
              id="ipam-import-status"
              className="full-select"
              value={importForm.status}
              onChange={(value) => setImportForm((prev: any) => ({ ...prev, status: value }))}
              options={STATUS_OPTIONS}
            />
          </div>
          <div className="field-stack ipam-span-2">
            <label htmlFor="ipam-import-content">CSV 内容 <span>每行：IP[,状态][,主机名][,使用人][,备注]</span></label>
            <TextArea
              id="ipam-import-content"
              rows={7}
              value={importForm.content}
              onChange={(event) => setImportForm((prev: any) => ({ ...prev, content: event.target.value }))}
              placeholder={'10.100.20.10,allocated,host-01,张三,会议室主机\n10.100.20.11,reserved,printer-01,行政部,网络打印机'}
            />
          </div>
        </div>
        <div style={{ marginTop: 8 }}>
          <Checkbox checked={importForm.overwrite} onChange={(event) => setImportForm((prev: any) => ({ ...prev, overwrite: event.target.checked }))}>
            覆盖已存在地址的状态、主机名、使用人和备注
          </Checkbox>
        </div>
        <Text type="secondary">不在目标网段内的地址计为无效，与其他网段冲突的地址会被跳过；单次最多导入 5000 行。</Text>
        {importResult && (
          <Alert
            style={{ marginTop: 8 }}
            type={importResult.invalid > 0 || importResult.skipped > 0 ? 'info' : 'success'}
            showIcon
            title={`新增 ${importResult.added ?? 0} 条，跳过 ${importResult.skipped ?? 0} 条，无效 ${importResult.invalid ?? 0} 条`}
            description={
              (importResult.samples || []).length > 0 ? (
                <ul className="ipam-sample-list">
                  {(importResult.samples || []).map((item: any, index: number) => (
                    <li key={`${item.value}-${index}`}><code>{item.value || '（空）'}</code>：{importReasonLabel(item.reason)}</li>
                  ))}
                </ul>
              ) : '全部地址已处理'
            }
          />
        )}
      </Modal>
    </Card>
  );
}
