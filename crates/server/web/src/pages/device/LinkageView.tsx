import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Collapse, Skeleton, Space, Tag, Typography } from 'antd';
import { ReloadOutlined, SyncOutlined } from '@ant-design/icons';
import SectionTitle from '../../components/SectionTitle';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime } from '../../lib/format';
import { LINK_ANOMALY_LABEL, LINK_SOURCE_LABEL, linkAnomalyText, linkStateMeta } from '../../lib/linkage';
import { Toast } from '../../lib/toast';

function stateTag(state?: string) {
  const meta = linkStateMeta(state);
  return <Tag color={meta.color}>{meta.label}</Tag>;
}

/** 设备详情的“资产与地址”视图：主机资产、部件数量、候选资产、当前/历史 IP 与联动异常。 */
export default function LinkageView({ api, clientId }: { api: any; clientId: string }) {
  const [data, setData] = useState<any>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState('');

  const load = useCallback(async (signal?: AbortSignal) => {
    try {
      const result = await api(`/api/admin/entities/device/${encodeURIComponent(clientId)}`, signal ? { signal } : undefined);
      setData(result || null);
      setError('');
      return true;
    } catch (reason) {
      if (!isAbortError(reason)) setError(errorText(reason));
      return false;
    } finally {
      setLoading(false);
    }
  }, [api, clientId]);

  useEffect(() => {
    setLoading(true);
    setData(null);
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  async function run(key: string, task: () => Promise<any>, message: string) {
    setBusy(key);
    try {
      await task();
      Toast.success({ content: message });
      await load();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setBusy('');
    }
  }

  function confirmHost(epandianId: string) {
    return run(`confirm:${epandianId}`, () => api('/api/admin/linkage/device-asset', {
      method: 'POST',
      json: { client_id: clientId, epandian_id: epandianId, scope: 'host' },
    }), '已确认主机资产关联');
  }

  function releaseHost(epandianId: string) {
    return run(`release:${epandianId}`, () => api('/api/admin/linkage/device-asset', {
      method: 'DELETE',
      json: { client_id: clientId, epandian_id: epandianId, scope: 'host' },
    }), '已解除资产关联');
  }

  function reconcile() {
    return run('reconcile', () => api('/api/admin/linkage/reconcile', { method: 'POST', json: {} }), '联动对账已完成');
  }

  function ignoreAnomaly(id: number) {
    return run(`ignore:${id}`, () => api(`/api/admin/linkage/anomalies/${id}/ignore`, { method: 'POST', json: {} }), '已忽略该联动异常');
  }

  if (loading && !data) return <Card className="inner-card"><Skeleton active paragraph={{ rows: 6 }} /></Card>;
  if (error && !data) {
    return (
      <Alert
        type="error"
        showIcon
        title="无法读取资产与地址关联"
        description={error}
        action={<Button size="small" onClick={() => void load()}>重试</Button>}
      />
    );
  }

  const hostAssets: any[] = data?.host_assets || [];
  const components: any[] = data?.components || [];
  const candidates: any[] = data?.candidate_assets || [];
  const currentIps: any[] = data?.current_ips || [];
  const historyIps: any[] = data?.history_ips || [];
  const anomalies: any[] = data?.anomalies || [];
  const componentUrl = `#/assets?tab=components&client_id=${encodeURIComponent(clientId)}`;

  return (
    <div className="linkage-view">
      <div className="linkage-toolbar">
        <SectionTitle>资产与地址</SectionTitle>
        <Space wrap size={8}>
          <Button size="small" icon={<SyncOutlined />} loading={busy === 'reconcile'} onClick={() => void reconcile()}>重新对账</Button>
          <Button size="small" icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>刷新</Button>
        </Space>
      </div>
      {error && <Alert style={{ marginBottom: 8 }} type="warning" showIcon title="刷新失败" description={error} />}
      <div className="linkage-grid">
        <Card
          className="inner-card"
          size="small"
          title="主机资产"
          extra={<Typography.Text type="secondary">部件关联 {data?.component_count ?? 0} 项</Typography.Text>}
        >
          {hostAssets.length === 0 ? (
            <Typography.Text type="secondary">尚未关联主机资产，可参考下方候选或前往部件关联核对。</Typography.Text>
          ) : (
            <ul className="linkage-list">
              {hostAssets.map((item) => (
                <li className="linkage-item" key={`${item.epandian_id}:${item.state}`}>
                  <div className="linkage-item-head">
                    <b>{item.asset_name || item.asset_code || item.epandian_id}</b>
                    {stateTag(item.state)}
                    <Tag>{LINK_SOURCE_LABEL[item.source] || item.source}</Tag>
                    {item.sync_presence === 'missing' && <Tag color="orange">资产已缺失</Tag>}
                  </div>
                  <div className="linkage-item-meta">
                    编码 {item.asset_code || '—'} · 资产编号 {item.epandian_id}
                    {item.evidence?.asset_serial ? ` · 资产序列号 ${item.evidence.asset_serial}` : ''}
                    {item.confidence ? ` · 置信度 ${item.confidence}` : ''}
                  </div>
                  <Space wrap size={6} className="linkage-item-actions">
                    <a href={`#/assets?tab=query&asset_id=${encodeURIComponent(item.epandian_id)}`}>查看资产</a>
                    {item.state === 'suggested' && (
                      <Button size="small" type="primary" loading={busy === `confirm:${item.epandian_id}`} onClick={() => void confirmHost(item.epandian_id)}>确认关联</Button>
                    )}
                    {item.state !== 'suggested' && (
                      <Button size="small" loading={busy === `release:${item.epandian_id}`} onClick={() => void releaseHost(item.epandian_id)}>解除关联</Button>
                    )}
                  </Space>
                </li>
              ))}
            </ul>
          )}
          <div className="linkage-footer">
            <a href={componentUrl}>前往部件关联（{components.length} 条记录）</a>
          </div>
        </Card>

        <Card className="inner-card" size="small" title="待确认候选">
          {candidates.length === 0 ? (
            <Typography.Text type="secondary">没有相似度达到阈值的候选资产。</Typography.Text>
          ) : (
            <ul className="linkage-list">
              {candidates.map((item) => (
                <li className="linkage-item" key={item.epandian_id}>
                  <div className="linkage-item-head">
                    <b>{item.asset_name || item.asset_code || item.epandian_id}</b>
                    <Tag color="orange">相似度 {item.score}</Tag>
                  </div>
                  <div className="linkage-item-meta">
                    编码 {item.asset_code || '—'} · 资产序列号 {item.serial_no || '—'}
                    {item.user_name ? ` · 使用人 ${item.user_name}` : ''} · {item.reason || '序列号相似'}
                  </div>
                  <Space wrap size={6} className="linkage-item-actions">
                    <a href={`#/assets?tab=query&asset_id=${encodeURIComponent(item.epandian_id)}`}>查看资产</a>
                    <Button size="small" type="primary" loading={busy === `confirm:${item.epandian_id}`} onClick={() => void confirmHost(item.epandian_id)}>确认为主机资产</Button>
                  </Space>
                </li>
              ))}
            </ul>
          )}
        </Card>

        <Card className="inner-card" size="small" title="当前 IP">
          {currentIps.length === 0 ? (
            <Typography.Text type="secondary">暂无活跃地址绑定；最近一次观测地址见下方历史地址。</Typography.Text>
          ) : (
            <ul className="linkage-list">
              {currentIps.map((item) => (
                <li className="linkage-item" key={item.address}>
                  <div className="linkage-item-head">
                    <a href={`#/ipam?tab=addresses&search=${encodeURIComponent(item.address)}`}><b>{item.address}</b></a>
                    {stateTag(item.state)}
                    <Tag>{LINK_SOURCE_LABEL[item.source] || item.source}</Tag>
                    {item.virtual && <Tag color="purple">虚拟网卡</Tag>}
                  </div>
                  <div className="linkage-item-meta">
                    {item.adapter ? `网卡 ${item.adapter} · ` : ''}
                    {item.network ? `网段 ${item.network} · ` : ''}
                    MAC {item.mac || '—'} · 最近观测 {humanTime(item.last_seen)} · 首次 {humanTime(item.first_seen)}
                  </div>
                </li>
              ))}
            </ul>
          )}
          {historyIps.length > 0 && (
            <Collapse
              ghost
              size="small"
              style={{ marginTop: 6 }}
              items={[{
                key: 'history',
                label: `历史地址（${historyIps.length}）`,
                children: (
                  <ul className="linkage-list">
                    {historyIps.map((item) => (
                      <li className="linkage-item" key={`${item.address}:${item.state}`}>
                        <div className="linkage-item-head">
                          <a href={`#/ipam?tab=addresses&search=${encodeURIComponent(item.address)}`}><b>{item.address}</b></a>
                          {stateTag(item.state)}
                          <Tag>{LINK_SOURCE_LABEL[item.source] || item.source}</Tag>
                          {item.virtual && <Tag color="purple">虚拟网卡</Tag>}
                        </div>
                        <div className="linkage-item-meta">
                          {item.adapter ? `网卡 ${item.adapter} · ` : ''}
                          MAC {item.mac || '—'} · 最近观测 {humanTime(item.last_seen)}
                        </div>
                      </li>
                    ))}
                  </ul>
                ),
              }]}
            />
          )}
        </Card>

        <Card className="inner-card" size="small" title="联动异常">
          {anomalies.length === 0 ? (
            <Typography.Text type="secondary">无待处理联动异常。</Typography.Text>
          ) : (
            <ul className="linkage-list">
              {anomalies.map((item) => (
                <li className="linkage-item" key={item.id}>
                  <div className="linkage-item-head">
                    <Tag color={item.severity === 'warning' ? 'orange' : 'blue'}>{LINK_ANOMALY_LABEL[item.kind] || item.kind}</Tag>
                    <Typography.Text type="secondary">最近检出 {humanTime(item.last_seen)}</Typography.Text>
                  </div>
                  <div className="linkage-item-meta">{linkAnomalyText(item) || '—'}</div>
                  <Space wrap size={6} className="linkage-item-actions">
                    <Button size="small" loading={busy === `ignore:${item.id}`} onClick={() => void ignoreAnomaly(item.id)}>忽略</Button>
                  </Space>
                </li>
              ))}
            </ul>
          )}
        </Card>
      </div>
    </div>
  );
}
