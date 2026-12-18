import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Descriptions, Input, List, Modal, Select, Space, Table, Tabs, Tag, Typography } from 'antd';
import DataTable from '../components/DataTable';
import PageHeader from '../components/PageHeader';
import { humanTime } from '../lib/format';
import { tablePagination } from '../lib/constants';
import { errorText } from '../lib/api';
import { Toast } from '../lib/toast';
import { useMediaQuery } from '../hooks/useMediaQuery';

const states: Record<string, [string, string]> = { matched: ['序列号已匹配', 'green'], confirmed_suggestion: ['智能匹配已确认', 'green'], suggested: ['智能候选待确认', 'orange'], ambiguous: ['多个匹配待核对', 'orange'], unmatched: ['未匹配', 'default'], no_serial: ['未采集序列号', 'default'] };

export default function AssetsPage({ api, devices, onOpenDevice }: any) {
  const isMobile = useMediaQuery('(max-width: 768px)');
  const [data, setData] = useState<any>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [selected, setSelected] = useState<any>(null);
  const [saving, setSaving] = useState(false);
  const [source, setSource] = useState<any>(null);
  const [syncing, setSyncing] = useState(false);
  const [query, setQuery] = useState('');
  const [partFilter, setPartFilter] = useState('all');
  const [stateFilter, setStateFilter] = useState('all');
  const [focusClientId, setFocusClientId] = useState(() => new URLSearchParams(window.location.hash.split('?')[1] || '').get('client_id') || '');
  const loadSource = useCallback(async () => { try { setSource(await api('/api/admin/assets/source-status')); } catch { setSource(null); } }, [api]);
  const load = useCallback(async () => {
    setLoading(true);
    try { setData(await api('/api/admin/assets/components')); setError(''); }
    catch (e) { setError(errorText(e)); }
    finally { setLoading(false); }
  }, [api]);
  useEffect(() => { void load(); void loadSource(); }, [load, loadSource]);
  async function syncSource() {
    setSyncing(true);
    try { await api('/api/admin/assets/source-sync', { method: 'POST' }); Toast.success({ content: '资产系统同步完成' }); await Promise.all([load(), loadSource()]); }
    catch (e) { Toast.error({ content: errorText(e) }); await loadSource(); }
    finally { setSyncing(false); }
  }
  async function update(path: string, body: any) {
    setSaving(true);
    try { await api(path, { method: 'POST', json: body }); setSelected(null); Toast.success({ content: '资产关联已更新' }); await load(); }
    catch (e) { Toast.error({ content: errorText(e) }); }
    finally { setSaving(false); }
  }
  const columns = [
    { title: '设备', width: '19%', render: (_: unknown, row: any) => <Button type="link" onClick={() => onOpenDevice(row.client_id)} style={{ height: 'auto', maxWidth: '100%', padding: 0, whiteSpace: 'normal', overflowWrap: 'anywhere', textAlign: 'left' }}>{row.device_name || '未知设备'}</Button> },
    { title: '部件', render: (_: unknown, row: any) => row.part_kind === 'computer' ? '整机' : '显示器' },
    { title: '采集序列号', dataIndex: 'serial' },
    { title: '关联状态', width: '18%', render: (_: unknown, row: any) => row.duplicate || row.shared_serial ? <Tag color="red" style={{ whiteSpace: 'normal' }}>序列号重复，待核对</Tag> : row.link ? <Tag style={{ whiteSpace: 'normal' }} color={row.link_current && !row.serial_changed ? 'green' : 'orange'}>{!row.link_current ? '资产不在当前批次' : row.serial_changed ? '资产序列号已变化' : '已确认'}</Tag> : row.candidates?.length ? <Tag color="orange" style={{ whiteSpace: 'normal' }}>候选待核对 · {row.candidates.length}</Tag> : <Tag>未匹配</Tag> },
    { title: '资产编码', render: (_: unknown, row: any) => row.link_current?.asset_code || row.link?.asset_code || '—' },
    { title: '使用人', render: (_: unknown, row: any) => row.link_current?.user_name || row.link?.user_name || '—' },
    { title: '操作', width: '14%', render: (_: unknown, row: any) => <Space wrap>{row.duplicate || row.shared_serial ? <Typography.Text type="secondary">先核对序列号</Typography.Text> : row.candidates?.length ? <Button size="small" onClick={() => setSelected(row)}>核对候选</Button> : <Typography.Text type="secondary">暂无候选</Typography.Text>}{row.link && <Button size="small" danger onClick={() => Modal.confirm({ title: '解除部件资产关联', content: '仅解除此部件的本地关联，资产系统中的数据不会被修改。', okText: '解除关联', cancelText: '取消', onOk: () => update('/api/admin/assets/components/unlink', { client_id: row.client_id, part_kind: row.part_kind, serial: row.serial }) })}>解除</Button>}</Space> },
  ];
  const historyColumns = [
    { title: '设备', render: (_: unknown, row: any) => <Button type="link" onClick={() => onOpenDevice(row.client_id)} style={{ height: 'auto', maxWidth: '100%', padding: 0, whiteSpace: 'normal', overflowWrap: 'anywhere', textAlign: 'left' }}>{row.note || row.hostname || row.client_id}</Button> },
    { title: '资产编码', dataIndex: 'asset_code', render: (v: string) => v || '—' },
    { title: '使用人', dataIndex: 'user_name', render: (v: string) => v || '—' },
    { title: '历史匹配状态', render: (_: unknown, row: any) => { const [label, color] = states[row.asset_match_state] || ['未同步', 'default']; return <Tag color={color}>{label}</Tag>; } },
    { title: '匹配序列号', dataIndex: 'asset_matched_serial', render: (v: string) => v || '—' },
    { title: '上次同步', dataIndex: 'asset_synced_at', render: humanTime },
  ];
  const candidateColumns = [
    { title: '资产', render: (_: unknown, row: any) => row.asset.asset_name || row.asset.asset_code || '—' },
    { title: '资产编码', render: (_: unknown, row: any) => row.asset.asset_code || '—' },
    { title: '资产序列号', render: (_: unknown, row: any) => row.asset.serial_no || '—' },
    { title: '使用人', render: (_: unknown, row: any) => row.asset.user_name || '—' },
    { title: '相似度', render: (_: unknown, row: any) => `${row.score}%` },
    { title: '操作', render: (_: unknown, row: any) => <Button type="primary" size="small" loading={saving} onClick={() => Modal.confirm({ title: '确认部件资产关联', content: `将 ${selected?.serial} 关联至 ${row.asset.asset_code || row.asset.asset_name || row.asset.epandian_id}。请确认部件类型和序列号。`, okText: '确认关联', cancelText: '取消', onOk: () => update('/api/admin/assets/components/confirm', { client_id: selected.client_id, part_kind: selected.part_kind, serial: selected.serial, asset_id: row.asset.epandian_id, generation: data.generation }) })}>确认</Button> },
  ];
  const rows = (data?.items || []).filter((row: any) => {
    const state = row.duplicate || row.shared_serial ? 'duplicate' : row.link ? (!row.link_current || row.serial_changed ? 'review' : 'linked') : row.candidates?.length ? 'review' : 'unmatched';
    const text = [row.client_id, row.device_name, row.serial, row.link_current?.asset_code, row.link?.asset_code, ...(row.candidates || []).map((item: any) => item.asset?.asset_code)].filter(Boolean).join(' ').toLowerCase();
    return (!focusClientId || row.client_id === focusClientId) && (partFilter === 'all' || row.part_kind === partFilter) && (stateFilter === 'all' || state === stateFilter) && text.includes(query.trim().toLowerCase());
  });
  return <>
    <PageHeader overline="ASSETS" title="资产管理" description="按设备和部件核对资产信息。" extra={<Button onClick={() => void load()} loading={loading}>刷新匹配</Button>} />
    <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
      <Card size="small" title="资产接口与同步" extra={<Button loading={syncing} onClick={() => Modal.confirm({ title: '同步资产系统', content: '从资产系统上游更新资产清单；未出现的资产将保留并标记为待核对。', okText: '开始同步', cancelText: '取消', onOk: syncSource })}>同步资产</Button>}>
        <Typography.Text>接口：{source?.asset_url || data?.asset_url || 'http://10.100.20.51:8088'}</Typography.Text><br />
        <Typography.Text type="secondary">{source?.status?.last_sync ? `最近任务：${source.status.last_sync.status === 'success' ? '成功' : source.status.last_sync.status === 'running' ? '进行中' : '失败'} · ${humanTime(source.status.last_sync.finished_at || source.status.last_sync.started_at)}` : '暂无同步状态'} · {source?.status?.schedule || '计划未获取'}</Typography.Text><br />
        {source?.status?.last_success && <><Typography.Text type="secondary">最近成功：{humanTime(source.status.last_success.finished_at)} · 当前批次 {source.status.presence?.present ?? '—'} 项 · 资产待核对 {source.status.presence?.missing ?? '—'} 项</Typography.Text><br /></>}
        {source?.status?.last_sync?.status === 'failed' && <><Typography.Text type="danger">最近同步失败：{source.status.last_sync.error || '请查看资产系统日志'}</Typography.Text><br /></>}
        <Typography.Text type="secondary">凭据由服务端管理；候选仅供人工核对，不会自动关联。</Typography.Text>
      </Card>
      {error && <Alert type="error" showIcon title="无法读取资产批次" description={error} action={<Button onClick={() => void load()}>重试</Button>} />}
      <Tabs items={[
        { key: 'components', label: '部件关联', children: <>{focusClientId && <Alert type="info" showIcon title="正在核对指定设备" description={<Space wrap><Typography.Text>{devices.find((device: any) => device.client_id === focusClientId)?.note || devices.find((device: any) => device.client_id === focusClientId)?.hostname || focusClientId}</Typography.Text><Button type="link" size="small" onClick={() => setFocusClientId('')}>查看全部设备</Button></Space>} /> }<Alert type="info" showIcon title="仅使用资产系统最近成功批次中存在的资产" description="显示器与整机分别核对；跨设备重复的显示器序列号需先核对采集或迁移记录。候选按相似度筛选，可能不包含全部近似记录。" /><Space wrap style={{ margin: '12px 0' }}><Input aria-label="搜索设备、序列号或资产编码" placeholder="搜索设备、序列号或资产编码" value={query} onChange={(e) => setQuery(e.target.value)} allowClear /><Select aria-label="部件筛选" value={partFilter} onChange={setPartFilter} options={[{value:'all',label:'全部部件'},{value:'computer',label:'整机'},{value:'display',label:'显示器'}]} /><Select aria-label="状态筛选" value={stateFilter} onChange={setStateFilter} options={[{value:'all',label:'全部状态'},{value:'review',label:'待核对'},{value:'duplicate',label:'序列号重复'},{value:'linked',label:'已确认'},{value:'unmatched',label:'未匹配'}]} /><Typography.Text type="secondary">显示 {rows.length} / {data?.items?.length || 0} 项</Typography.Text></Space>{isMobile ? <List key={`${query}:${partFilter}:${stateFilter}:${focusClientId}`} loading={loading} dataSource={rows} pagination={{ defaultPageSize: 20, showSizeChanger: true, pageSizeOptions: [10, 20, 50, 100], size: 'small', showLessItems: true }} renderItem={(row: any) => <List.Item><Card size="small" style={{ width: '100%' }} title={columns[0].render!(undefined, row)} extra={columns[1].render!(undefined, row)}><Descriptions size="small" column={1} items={[{ key: 'serial', label: '采集序列号', children: row.serial || '—' }, { key: 'status', label: '关联状态', children: columns[3].render!(undefined, row) }, { key: 'asset', label: '资产编码', children: columns[4].render!(undefined, row) }, { key: 'user', label: '使用人', children: columns[5].render!(undefined, row) }]} />{columns[6].render!(undefined, row)}</Card></List.Item>} /> : <DataTable columns={columns} dataSource={rows} loading={loading} rowKey={(row: any) => `${row.client_id}:${row.part_kind}:${row.serial}`} pagination={tablePagination(20, `${query}:${partFilter}:${stateFilter}:${focusClientId}`)} />}</> },
        { key: 'history', label: '历史设备记录', children: <><Alert type="warning" showIcon title="历史设备级记录" description="整机和显示器可能混在一起，仅供核对，旧记录已停止自动更新。" /><DataTable columns={historyColumns} dataSource={devices} rowKey="client_id" pagination={tablePagination(20)} /></> },
      ]} />
    </Space>
    <Modal title={`核对候选 · ${selected?.serial || ''}`} open={!!selected} footer={null} onCancel={() => setSelected(null)} width="min(900px, calc(100vw - 32px))" destroyOnHidden>{isMobile ? <List dataSource={selected?.candidates || []} renderItem={(row: any) => <List.Item><Card size="small" style={{ width: '100%' }} title={candidateColumns[0].render(undefined, row)}><Descriptions size="small" column={1} items={[{ key: 'code', label: '资产编码', children: candidateColumns[1].render(undefined, row) }, { key: 'serial', label: '资产序列号', children: candidateColumns[2].render(undefined, row) }, { key: 'user', label: '使用人', children: candidateColumns[3].render(undefined, row) }, { key: 'score', label: '相似度', children: candidateColumns[4].render(undefined, row) }]} />{candidateColumns[5].render(undefined, row)}</Card></List.Item>} /> : <Table size="small" tableLayout="fixed" columns={candidateColumns} dataSource={selected?.candidates || []} rowKey={(row: any) => row.asset.epandian_id} pagination={false} />}</Modal>
  </>;
}
