import { useCallback, useEffect, useRef, useState } from 'react';
import { Alert, Button, Card, Collapse, Input, Modal, Skeleton, Space, Table, Tag, Typography } from 'antd';
import { PlusOutlined, ReloadOutlined, SyncOutlined } from '@ant-design/icons';
import SectionTitle from '../../components/SectionTitle';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime } from '../../lib/format';
import { LINK_ANOMALY_LABEL, LINK_SOURCE_LABEL, assetOccupiedBy, linkAnomalyText, linkStateMeta } from '../../lib/linkage';
import { Toast } from '../../lib/toast';

function stateTag(state?: string) {
  const meta = linkStateMeta(state);
  return <Tag color={meta.color}>{meta.label}</Tag>;
}

/** 设备详情的“资产与地址”视图：主机资产、部件数量、候选资产、当前/历史 IP 与联动异常。 */
export default function LinkageView({ api, clientId, onRefresh }: { api: any; clientId: string; onRefresh?: () => any }) {
  const [data, setData] = useState<any>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState('');
  const [feedback, setFeedback] = useState<{ type: 'success' | 'error'; text: string } | null>(null);
  const busyRef = useRef(false);
  const [manualOpen, setManualOpen] = useState(false);
  const [manualQuery, setManualQuery] = useState('');
  const [manualItems, setManualItems] = useState<any[]>([]);
  const [manualLoading, setManualLoading] = useState(false);
  const [manualError, setManualError] = useState('');
  const [manualSelected, setManualSelected] = useState('');
  const [bindOpen, setBindOpen] = useState(false);
  const [bindAddress, setBindAddress] = useState('');
  const [bindMac, setBindMac] = useState('');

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
    setFeedback(null);
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  async function run(key: string, task: () => Promise<any>, message: string, onSuccess?: (result: any) => any, feedbackText?: string | ((result: any) => string)) {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(key);
    try {
      const result = await task();
      Toast.success({ content: message });
      setFeedback({ type: 'success', text: typeof feedbackText === 'function' ? feedbackText(result) : (feedbackText || message) });
      await Promise.all([onSuccess?.(result), load()]);
    } catch (reason) {
      const text = errorText(reason);
      Toast.error({ content: text });
      setFeedback({ type: 'error', text });
    } finally {
      busyRef.current = false;
      setBusy('');
    }
  }

  function confirmHost(epandianId: string, assetName?: string) {
    return run(`confirm:${epandianId}`, () => api('/api/admin/linkage/device-asset', {
      method: 'POST',
      json: { client_id: clientId, epandian_id: epandianId, scope: 'host' },
    }), '已确认主机资产关联', onRefresh, `已确认「${assetName || epandianId}」为主机资产，设备资产编码与使用人已同步`);
  }

  function releaseHost(epandianId: string, assetName?: string) {
    return run(`release:${epandianId}`, () => api('/api/admin/linkage/device-asset', {
      method: 'DELETE',
      json: { client_id: clientId, epandian_id: epandianId, scope: 'host' },
    }), '已解除资产关联', onRefresh, (result) => result?.auto_reattach
      ? `已解除自动建议「${assetName || epandianId}」；下次对账若序列号仍匹配会重新生成建议，如需长期排除请改关联其他资产`
      : `已解除与「${assetName || epandianId}」的人工关联，设备资产编码与使用人已清空`);
  }

  function releaseIp(address: string) {
    return run(`release-ip:${address}`, () => api('/api/admin/linkage/device-address', {
      method: 'DELETE',
      json: { client_id: clientId, address },
    }), '已解除地址绑定', onRefresh, `已解除地址 ${address} 的绑定；设备继续上报该地址也不会自动恢复，需手工重新绑定`);
  }

  function submitBind() {
    const address = bindAddress.trim();
    if (!address || busyRef.current) return;
    return run('bind-ip', () => api('/api/admin/linkage/device-address', {
      method: 'POST',
      json: { client_id: clientId, address, mac: bindMac.trim() || undefined },
    }), '已手工绑定地址', () => { setBindOpen(false); setBindAddress(''); setBindMac(''); return onRefresh?.(); },
    (result) => `已绑定地址 ${address} 为人工来源${result?.virtual ? '（虚拟网卡，不参与 IP 冲突判定）' : ''}`);
  }

  function reconcile() {
    return run('reconcile', () => api('/api/admin/linkage/reconcile', { method: 'POST', json: {} }), '联动对账已完成');
  }

  function ignoreAnomaly(id: number) {
    return run(`ignore:${id}`, () => api(`/api/admin/linkage/anomalies/${id}/ignore`, { method: 'POST', json: {} }), '已忽略该联动异常');
  }

  useEffect(() => {
    if (!manualOpen) return;
    const controller = new AbortController();
    const timer = window.setTimeout(async () => {
      setManualLoading(true);
      setManualError('');
      try {
        const q = manualQuery.trim();
        const result = await api(`/api/admin/it-assets/assets?q=${encodeURIComponent(q)}&page=1&page_size=20`, { signal: controller.signal });
        if (!controller.signal.aborted) setManualItems(Array.isArray(result?.items) ? result.items : []);
      } catch (reason) {
        if (!isAbortError(reason)) setManualError(errorText(reason));
      } finally {
        if (!controller.signal.aborted) setManualLoading(false);
      }
    }, manualQuery ? 250 : 0);
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [api, manualOpen, manualQuery]);

  function openManual() {
    setManualQuery('');
    setManualSelected('');
    setManualError('');
    setManualOpen(true);
  }

  async function submitManual() {
    if (!manualSelected || busyRef.current) return;
    busyRef.current = true;
    setBusy('manual');
    const assetName = manualItems.find((item) => item.epandian_id === manualSelected)?.asset_name || manualSelected;
    try {
      await api('/api/admin/linkage/device-asset', {
        method: 'POST',
        json: { client_id: clientId, epandian_id: manualSelected, scope: 'host' },
      });
      Toast.success({ content: '已手动关联主机资产' });
      setFeedback({ type: 'success', text: `已手动关联「${assetName}」为主机资产，设备资产编码与使用人已同步` });
      await Promise.all([onRefresh?.(), load()]);
      setManualOpen(false);
    } catch (reason) {
      const text = errorText(reason);
      Toast.error({ content: text });
      setFeedback({ type: 'error', text });
    } finally {
      busyRef.current = false;
      setBusy('');
    }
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
  const selectedAsset = manualItems.find((item) => item.epandian_id === manualSelected);
  const occupiedBy = assetOccupiedBy(selectedAsset?.linkage, clientId);
  const manualColumns: any[] = [
    {
      title: '资产名称 / 编号',
      render: (_: unknown, row: any) => (
        <div className="asset-link-cell">
          <b>{row.asset_name || row.asset_code || row.epandian_id}</b>
          <span className="asset-link-state">资产编号 {row.epandian_id}{row.asset_code ? ` · 编码 ${row.asset_code}` : ''}</span>
        </div>
      ),
    },
    {
      title: '序列号 / 使用人',
      width: 240,
      render: (_: unknown, row: any) => (
        <div className="asset-link-cell">
          <span>{row.serial_no || '—'}</span>
          <span className="asset-link-state">{row.user_name ? `使用人 ${row.user_name}` : '未登记使用人'}{row.category ? ` · ${row.category}` : ''}</span>
        </div>
      ),
    },
    {
      title: '当前关联',
      width: 180,
      render: (_: unknown, row: any) => {
        const link = row.linkage;
        if (!link) return <Typography.Text type="secondary">未关联设备</Typography.Text>;
        const conflict = Boolean(assetOccupiedBy(link, clientId));
        return <Tag color={conflict ? 'orange' : 'blue'}>{link.device_name}（{linkStateMeta(link.state)?.label || link.state}）</Tag>;
      },
    },
  ];

  return (
    <div className="linkage-view">
      <div className="linkage-toolbar">
        <SectionTitle>资产与地址</SectionTitle>
        <Space wrap size={8}>
          <Button size="small" icon={<SyncOutlined />} loading={busy === 'reconcile'} disabled={Boolean(busy)} onClick={() => void reconcile()}>重新对账</Button>
          <Button size="small" icon={<ReloadOutlined />} loading={loading && !busy} disabled={Boolean(busy)} onClick={() => void load()}>刷新</Button>
        </Space>
      </div>
      {feedback && (
        <Alert
          style={{ marginBottom: 8 }}
          type={feedback.type}
          showIcon
          closable
          message={feedback.text}
          onClose={() => setFeedback(null)}
        />
      )}
      {error && <Alert style={{ marginBottom: 8 }} type="warning" showIcon title="刷新失败" description={error} />}
      <div className="linkage-grid">
        <Card
          className="inner-card"
          size="small"
          title="主机资产"
          extra={(
            <Space size={8} wrap>
              <Typography.Text type="secondary">部件关联 {data?.component_count ?? 0} 项</Typography.Text>
              <Button size="small" type="primary" icon={<PlusOutlined />} disabled={Boolean(busy)} loading={busy === 'manual'} onClick={openManual}>手动关联资产</Button>
            </Space>
          )}
        >
          {hostAssets.length === 0 ? (
            <Typography.Text type="secondary">尚未关联主机资产，可手动关联资产、确认下方候选或前往部件关联核对。</Typography.Text>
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
                      <Button size="small" type="primary" loading={busy === `confirm:${item.epandian_id}`} disabled={Boolean(busy)} onClick={() => void confirmHost(item.epandian_id, item.asset_name || item.asset_code)}>确认关联</Button>
                    )}
                    <Button size="small" loading={busy === `release:${item.epandian_id}`} disabled={Boolean(busy)} onClick={() => void releaseHost(item.epandian_id, item.asset_name || item.asset_code)}>
                      {item.source === 'auto' ? '解除建议' : '解除关联'}
                    </Button>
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
              {candidates.map((item) => {
                const candidateOccupiedBy = assetOccupiedBy(item.linkage, clientId);
                return (
                  <li className="linkage-item" key={item.epandian_id}>
                    <div className="linkage-item-head">
                      <b>{item.asset_name || item.asset_code || item.epandian_id}</b>
                      <Tag color="orange">相似度 {item.score}</Tag>
                    </div>
                    <div className="linkage-item-meta">
                      编码 {item.asset_code || '—'} · 资产序列号 {item.serial_no || '—'}
                      {item.user_name ? ` · 使用人 ${item.user_name}` : ''} · {item.reason || '序列号相似'}
                    </div>
                    {candidateOccupiedBy && (
                      <Typography.Text type="warning" className="linkage-item-meta">
                        已人工关联设备「{candidateOccupiedBy}」，需先解除原关联
                      </Typography.Text>
                    )}
                    <Space wrap size={6} className="linkage-item-actions">
                      <a href={`#/assets?tab=query&asset_id=${encodeURIComponent(item.epandian_id)}`}>查看资产</a>
                      <Button size="small" type="primary" loading={busy === `confirm:${item.epandian_id}`} disabled={Boolean(busy) || Boolean(candidateOccupiedBy)} onClick={() => void confirmHost(item.epandian_id, item.asset_name || item.asset_code)}>确认为主机资产</Button>
                    </Space>
                  </li>
                );
              })}
            </ul>
          )}
        </Card>

        <Card
          className="inner-card"
          size="small"
          title="当前 IP"
          extra={(
            <Button size="small" icon={<PlusOutlined />} disabled={Boolean(busy)} onClick={() => { setBindAddress(''); setBindMac(''); setBindOpen(true); }}>绑定地址</Button>
          )}
        >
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
                  <Space wrap size={6} className="linkage-item-actions">
                    <a href={`#/nms?tab=access&q=${encodeURIComponent(item.address)}`}>查看接入端口</a>
                    <Button size="small" loading={busy === `release-ip:${item.address}`} disabled={Boolean(busy)} onClick={() => void releaseIp(item.address)}>解除绑定</Button>
                  </Space>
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
                    <Button size="small" loading={busy === `ignore:${item.id}`} disabled={Boolean(busy)} onClick={() => void ignoreAnomaly(item.id)}>忽略</Button>
                  </Space>
                </li>
              ))}
            </ul>
          )}
        </Card>
      </div>
      <Modal
        title="手动关联主机资产"
        open={manualOpen}
        onCancel={() => { if (busy !== 'manual') setManualOpen(false); }}
        onOk={() => void submitManual()}
        okText="关联资产"
        cancelText="取消"
        confirmLoading={busy === 'manual' && manualOpen}
        okButtonProps={{ disabled: !manualSelected || Boolean(occupiedBy) || busy === 'manual' }}
        cancelButtonProps={{ disabled: busy === 'manual' }}
        width={760}
        destroyOnHidden
      >
        <Typography.Paragraph type="secondary" style={{ marginBottom: 10 }}>
          按资产编号、名称、编码、序列号或使用人检索资产台账，选中后建立人工主机关联并同步资产编码与使用人。
        </Typography.Paragraph>
        <Input
          allowClear
          value={manualQuery}
          onChange={(event) => {
            setManualQuery(event.target.value);
            setManualSelected('');
          }}
          placeholder="搜索资产编号 / 名称 / 编码 / 序列号 / 使用人"
          style={{ marginBottom: 10 }}
        />
        {manualError && <Alert style={{ marginBottom: 10 }} type="error" showIcon title="资产台账读取失败" description={manualError} />}
        {occupiedBy && (
          <Alert
            style={{ marginBottom: 10 }}
            type="warning"
            showIcon
            title={`该资产已人工关联设备「${occupiedBy}」`}
            description="请先到原设备解除关联后再关联，避免同一资产被多台设备占用。"
          />
        )}
        <Table
          rowKey="epandian_id"
          size="small"
          columns={manualColumns}
          dataSource={manualItems}
          loading={manualLoading}
          pagination={false}
          scroll={{ y: 360 }}
          locale={{ emptyText: '没有匹配的资产' }}
          rowSelection={{
            type: 'radio',
            selectedRowKeys: manualSelected ? [manualSelected] : [],
            onChange: (keys) => setManualSelected(String(keys[0] || '')),
          }}
          onRow={(row: any) => ({
            onClick: () => setManualSelected(row.epandian_id),
          })}
        />
      </Modal>
      <Modal
        title="手工绑定地址"
        open={bindOpen}
        onCancel={() => { if (busy !== 'bind-ip') setBindOpen(false); }}
        onOk={() => void submitBind()}
        okText="绑定地址"
        cancelText="取消"
        confirmLoading={busy === 'bind-ip' && bindOpen}
        okButtonProps={{ disabled: !bindAddress.trim() || busy === 'bind-ip' }}
        cancelButtonProps={{ disabled: busy === 'bind-ip' }}
        width={460}
        destroyOnHidden
      >
        <Typography.Paragraph type="secondary" style={{ marginBottom: 10 }}>
          以人工来源写入地址绑定（置信度 100）。虚拟/隧道网卡 MAC 不参与 IP 冲突判定；已解除的绑定不会被设备上报自动恢复，需手工重新绑定。
        </Typography.Paragraph>
        <Input
          allowClear
          value={bindAddress}
          onChange={(event) => setBindAddress(event.target.value)}
          placeholder="IP 地址，如 10.100.137.46"
        />
        <Input
          allowClear
          value={bindMac}
          onChange={(event) => setBindMac(event.target.value)}
          placeholder="MAC 地址（可选，留空沿用既有网卡属性）"
          style={{ marginTop: 8 }}
        />
      </Modal>
    </div>
  );
}
