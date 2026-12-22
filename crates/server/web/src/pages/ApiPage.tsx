import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Input, Modal, Space, Table, Tag, Typography } from 'antd';
import PageHeader from '../components/PageHeader';
import { errorText } from '../lib/api';
import { Toast } from '../lib/toast';
import { humanTime } from '../lib/format';

const endpoints = [
  ['/clients', '设备列表'], ['/clients/{id}', '设备详情'], ['/clients/{id}/telemetry', '遥测历史'],
  ['/clients/{id}/events', '设备事件'], ['/clients/{id}/network-statistics/samples?period=day', '网络统计'],
  ['/search?q=关键词', '搜索'], ['/events', '全局事件'], ['/alerts', '当前告警'], ['/operations/summary', '运维汇总'],
  ['/it-assets/dashboard', '资产看板统计'], ['/it-assets/stats', '资产同步状态'], ['/it-assets/filters', '资产筛选项'],
  ['/it-assets/assets?page=1&page_size=20', '资产查询'], ['/it-assets/assets/{id}', '资产详情'],
];

export default function ApiPage({ api }: any) {
  const [items, setItems] = useState<any[]>([]);
  const [name, setName] = useState('');
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const load = useCallback(async () => {
    try { const data = await api('/api/admin/api-tokens'); setItems(data.items || []); setError(''); }
    catch (err) { setError(errorText(err)); }
  }, [api]);
  useEffect(() => { void load(); }, [load]);
  async function create() {
    setBusy(true);
    try { const result = await api('/api/admin/api-tokens', { method: 'POST', json: { name } }); setToken(result.token); setName(''); await load(); }
    catch (err) { Toast.error({ content: errorText(err) }); }
    finally { setBusy(false); }
  }
  return <>
    <PageHeader overline="INTEGRATION" title="接口与令牌" description="管理只读集成令牌并查看 API 调用方式。" />
    {error && <Alert type="error" showIcon message={error} action={<Button size="small" onClick={() => void load()}>重试</Button>} />}
    <div className="api-layout">
    <Card className="inner-card api-token-card" title="API 令牌">
      <Typography.Paragraph type="secondary">令牌仅可读取版本化接口，创建后只显示一次；撤销立即生效。</Typography.Paragraph>
      <Space wrap><Input aria-label="令牌名称" placeholder="例如：监控平台" value={name} onChange={(e) => setName(e.target.value)} maxLength={80} /><Button type="primary" loading={busy} disabled={!name.trim()} onClick={() => void create()}>创建令牌</Button></Space>
      <Table size="small" rowKey="id" dataSource={items} pagination={{ pageSize: 20, hideOnSinglePage: true }} columns={[
        { title: '名称', dataIndex: 'name' }, { title: '状态', dataIndex: 'revoked_at', render: (value) => <Tag color={value ? 'default' : 'green'}>{value ? '已撤销' : '有效'}</Tag> },
        { title: '创建时间', dataIndex: 'created_at', render: humanTime },
        { title: '操作', render: (_, row) => row.revoked_at ? <Typography.Text type="secondary">—</Typography.Text> : <Button danger size="small" onClick={() => Modal.confirm({ title: '撤销 API 令牌', content: `撤销“${row.name}”后，使用它的集成将立即无法访问。`, okText: '撤销令牌', cancelText: '取消', okButtonProps: { danger: true }, onOk: async () => { try { await api(`/api/admin/api-tokens/${row.id}`, { method: 'DELETE' }); await load(); Toast.success({ content: '令牌已撤销' }); } catch (err) { Toast.error({ content: errorText(err) }); throw err; } } })}>撤销</Button> },
      ]} />
    </Card>
    <Card className="inner-card api-reference-card" title="接口说明">
      <Typography.Paragraph>基础路径：<Typography.Text code>{`${window.location.origin}/api/v1`}</Typography.Text>。请求头：<Typography.Text code>Authorization: Bearer &lt;API令牌&gt;</Typography.Text>。</Typography.Paragraph>
      <Typography.Paragraph type="secondary">网络统计 period 支持 day、week、month；路径中的 id 为设备标识。请在受保护的网络或 HTTPS 下传输令牌。</Typography.Paragraph>
      <Table size="small" rowKey="path" pagination={false} dataSource={endpoints.map(([path, description]) => ({ path, description }))} columns={[{ title: '方法', render: () => <Tag color="green">GET</Tag> }, { title: '路径', dataIndex: 'path', render: (value) => <Typography.Text code>{value}</Typography.Text> }, { title: '说明', dataIndex: 'description' }]} />
      <Typography.Paragraph><a href="/api/openapi.json" target="_blank" rel="noreferrer">查看 OpenAPI JSON</a></Typography.Paragraph>
    </Card>
    </div>
    <Modal title="保存 API 令牌" open={!!token} footer={<Button type="primary" onClick={() => setToken('')}>已保存</Button>} onCancel={() => setToken('')}>
      <Alert type="warning" showIcon message="令牌仅显示这一次，请立即保存。关闭后无法再次查看。" />
      <Typography.Paragraph copyable={{ text: token }}><Typography.Text code>{token}</Typography.Text></Typography.Paragraph>
    </Modal>
  </>;
}
