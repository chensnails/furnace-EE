import { useCallback, useEffect, useState } from 'react';
import { Button, Card, Checkbox, Input, Modal, Select, Skeleton, Space, Switch, Tag, Typography } from 'antd';
import { Toast } from '../lib/toast';
import SectionTitle from '../components/SectionTitle';
import { CopyOutlined } from '@ant-design/icons';
import PageHeader from '../components/PageHeader';
import { RecordsTable } from '../components/RecordsTable';
import { ErrorState } from '../components/StateViews';
import { errorText } from '../lib/api';
import { copyText } from '../lib/clipboard';

const { Text } = Typography;
const COLLECTION_STATE: Record<string, [string, string]> = {
  success: ['正常', 'green'], partial: ['部分', 'orange'], empty: ['无数据', 'default'],
  timeout: ['超时', 'red'], permission_denied: ['权限不足', 'red'], failed: ['失败', 'red'],
};

export default function AgentsPage({ api }: any) {
  const [keys, setKeys] = useState<any[]>([]);
  const [proxy, setProxy] = useState({ enabled: false, url: 'https://proxy.9610000.xyz' });
  const [name, setName] = useState('');
  const [scope, setScope] = useState('single');
  const [autoUpdate, setAutoUpdate] = useState(false);
  const [created, setCreated] = useState<any>(null);
  const [saving, setSaving] = useState(false);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState('');
  const [quality, setQuality] = useState<any>(null);
  const [qualityError, setQualityError] = useState('');
  const origin = window.location.origin;

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [keyData, proxyData] = await Promise.all([api('/api/admin/probe-keys'), api('/api/admin/agnet-proxy')]);
      setKeys(keyData.keys || []);
      setProxy(proxyData);
      setLoadError('');
    } catch (error) {
      setLoadError(errorText(error));
    } finally {
      setLoading(false);
    }
  }, [api]);
  useEffect(() => { void load(); }, [load]);
  useEffect(() => {
    const controller = new AbortController();
    api('/api/admin/collection-quality', { signal: controller.signal }).then((result) => { if (!controller.signal.aborted) { setQuality(result); setQualityError(''); } }).catch((error) => { if (!controller.signal.aborted) setQualityError(errorText(error)); });
    return () => controller.abort();
  }, [api]);

  async function mutate(run) {
    setSaving(true);
    try {
      await run();
      await load();
    } catch (error) {
      Toast.error({ content: errorText(error) });
    } finally {
      setSaving(false);
    }
  }

  async function create() {
    if (!name.trim()) { Toast.warning({ content: '请输入密钥名称' }); return; }
    await mutate(async () => {
      const result = await api('/api/admin/probe-keys', { method: 'POST', json: { name, scope, server_url: origin, auto_update: autoUpdate } });
      setCreated({ id: result.id, name, token: result.token });
      setName('');
    });
  }

  const command = (token) => `Invoke-RestMethod -Uri '${origin}/api/probe/install/windows/${token}?server_url=${encodeURIComponent(origin)}' | Invoke-Expression`;
  async function show(id) {
    try { setCreated(await api(`/api/admin/probe-keys/${id}`)); }
    catch (error) { Toast.error({ content: errorText(error) }); }
  }
  const copy = async (text, message) => {
    try { await copyText(text); Toast.success({ content: message }); }
    catch { Modal.error({ title: '复制失败', content: <><p>浏览器未允许复制，请手动选中以下内容并复制：</p><Input.TextArea readOnly autoSize value={text} onFocus={(event) => event.currentTarget.select()} /></> }); }
  };

  const columns = [
    { title: '名称', dataIndex: 'name' },
    { title: '用途', dataIndex: 'scope', render: (value) => value === 'shared' ? '通用密钥' : '单台设备' },
    { title: '设备数', dataIndex: 'device_count' },
    { title: '自动更新', dataIndex: 'auto_update', render: (value, row) => <Switch checked={value} aria-label={`${row.name} 自动更新`} onChange={(checked) => mutate(() => api(`/api/admin/probe-keys/${row.id}`, { method: 'PUT', json: { auto_update: checked } }))} /> },
    { title: '创建时间', dataIndex: 'created_at', render: (value) => (value ? new Date(value).toLocaleString('zh-CN') : '—') },
    {
      title: '操作',
      render: (_, row) => (
        <Space>
          <Button size="small" onClick={() => void show(row.id)}>安装命令</Button>
          <Button size="small" danger onClick={() => confirmRevoke(row, () => mutate(() => api(`/api/admin/probe-keys/${row.id}`, { method: 'DELETE' })))}>撤销</Button>
        </Space>
      ),
    },
  ];

  return (
    <>
      <PageHeader overline="AGENT CONTROL" title="节点管理" description="管理 agnet 安装密钥、自动更新策略和 GitHub 下载代理。" extra={<Tag color="blue">{keys.length} 个密钥</Tag>} />
      <Card className="inner-card" title="采集覆盖与诊断" size="small">
        <Text type="secondary">按 agnet 版本汇总最新快照；旧版未提供分项状态时显示为未覆盖。</Text>
        {qualityError && <Text type="danger">读取失败：{qualityError}</Text>}
        {quality && <><RecordsTable title="版本覆盖" columns={[{title:'客户端版本',dataIndex:'version'},{title:'设备数',dataIndex:'devices'},{title:'提供分项状态',dataIndex:'with_status'},{title:'存在采集异常',dataIndex:'with_errors'},{title:'更新异常',dataIndex:'update_errors'},{title:'平均采集耗时',dataIndex:'average_elapsed_ms',render:(value) => value == null ? '—' : `${value} ms`}]} records={(quality.versions || []).map((item,index) => ({...item,id:index}))} empty="暂无节点快照" /><RecordsTable title="异常项目" columns={[{title:'采集项',dataIndex:'section'},{title:'异常次数',dataIndex:'count'}]} records={(quality.errors || []).map((item,index) => ({...item,id:index}))} empty="当前快照无采集异常" /></>}
        {quality && <RecordsTable title="设备采集情况" columns={[{title:'设备',dataIndex:'name'},{title:'客户端版本',dataIndex:'version'},{title:'更新检查',render:(_,row)=>row.update_error?<Space orientation="vertical" size={0}><Tag color="red">更新异常</Tag><Text type="danger">{row.update_error}</Text></Space>:row.update_checked_at?<Space size={4}><Tag color="green">正常</Tag><Text type="secondary">{new Date(row.update_checked_at).toLocaleString('zh-CN')}</Text></Space>:row.policy_checked_at?<Space size={4}><Tag>仅策略检查</Tag><Text type="secondary">{new Date(row.policy_checked_at).toLocaleString('zh-CN')}</Text></Space>:<Tag>未上报</Tag>},{title:'最近上报',dataIndex:'last_seen',render:(v)=>v?new Date(v).toLocaleString('zh-CN'):'—'},{title:'快照状态',dataIndex:'snapshot_state',render:(v)=>v==='available'?<Tag color="green">可解析</Tag>:v==='invalid'?<Tag color="red">格式异常</Tag>:<Tag>无快照</Tag>},{title:'分项状态',render:(_,row)=>(row.collection_statuses||[]).length?<Space wrap>{row.collection_statuses.map((item:any,index:number)=>{const [label,color]=COLLECTION_STATE[item.state]||[item.state,'default'];return <Tag key={`${item.section}-${index}`} color={color}>{item.section} · {label}</Tag>;})}</Space>:<Tag>旧版未提供</Tag>},{title:'采集异常',render:(_,row)=>(row.collection_issues||[]).length? <Space orientation="vertical" size={0}>{row.collection_issues.map((issue:any,index:number)=><Typography.Text key={`${issue.section}-${index}`} type="danger">{issue.section}：{issue.detail}</Typography.Text>)}</Space>:'无'},{title:'采集耗时',dataIndex:'elapsed_ms',render:(v)=>v==null?'—':`${v} ms`},{title:'采集时间',dataIndex:'collected_at',render:(v)=>v?new Date(v).toLocaleString('zh-CN'):'—'}]} records={quality.devices || []} empty="暂无探针" />}
      </Card>
      {loadError && <ErrorState message={loadError} onRetry={() => void load()} />}
      <div className="ops-two-col agent-settings-grid">
        <Card className="inner-card">
          <SectionTitle>下载设置</SectionTitle>
          <Text type="secondary">代理仅用于从 GitHub 下载新版 agnet。</Text>
          <div className="field-check"><Checkbox checked={proxy.enabled} onChange={(event) => setProxy((previous) => ({ ...previous, enabled: event.target.checked }))}>启用 GitHub 加速站</Checkbox></div>
          <div className="field-stack"><label htmlFor="agnet-proxy-url">加速站地址 <span>HTTPS</span></label><Input id="agnet-proxy-url" value={proxy.url} onChange={(event) => setProxy((previous) => ({ ...previous, url: event.target.value }))} placeholder="https://proxy.example.com" /></div>
          <Button type="primary" loading={saving} onClick={() => mutate(() => api('/api/admin/agnet-proxy', { method: 'PUT', json: proxy }))}>保存下载设置</Button>
        </Card>
        <Card className="inner-card">
          <SectionTitle>生成安装密钥</SectionTitle>
          <div className="field-stack"><label htmlFor="probe-key-name">密钥名称</label><Input id="probe-key-name" value={name} onChange={(event) => setName(event.target.value)} placeholder="例如：财务部设备" /></div>
          <div className="field-stack"><label htmlFor="probe-key-scope">密钥用途</label><Select id="probe-key-scope" className="full-select" value={scope} onChange={setScope} options={[{ value: 'single', label: '单台设备' }, { value: 'shared', label: '通用密钥（批量装机）' }]} /></div>
          <div className="field-check"><Checkbox checked={autoUpdate} onChange={(event) => setAutoUpdate(event.target.checked)}>自动更新 agnet</Checkbox><Text type="secondary">开启后，使用此密钥安装的 agnet 会定期检查更新。</Text></div>
          <Button type="primary" loading={saving} disabled={!name.trim()} onClick={() => void create()}>生成密钥和安装命令</Button>
        </Card>
      </div>
      {created?.token && (
        <Card className="inner-card secret-card">
          <div className="card-toolbar">
            <div><SectionTitle>安装命令 · {created.name}</SectionTitle><Text type="secondary">请妥善保管密钥，命令仅包含 Windows 管理员 PowerShell。</Text></div>
            <Button onClick={() => setCreated(null)}>关闭</Button>
          </div>
          <pre>{command(created.token)}</pre>
          <Space wrap>
            <Button type="primary" icon={<CopyOutlined />} onClick={() => copy(command(created.token), '已复制命令')}>复制安装命令</Button>
            <Button onClick={() => copy(created.token, '已复制密钥')}>复制密钥</Button>
          </Space>
        </Card>
      )}
      {loading && !keys.length ? <Card className="inner-card"><Skeleton active paragraph={{ rows: 3 }} /></Card> : !loadError && <RecordsTable title="已创建的密钥" columns={columns} records={keys} empty="尚未创建密钥" />}
    </>
  );
}

function confirmRevoke(row, onOk) {
  Modal.confirm({
    title: '撤销 agnet 密钥',
    content: `确定撤销“${row.name}”吗？已安装的该密钥探针将无法继续上报。`,
    okButtonProps: { danger: true },
    onOk,
  });
}
