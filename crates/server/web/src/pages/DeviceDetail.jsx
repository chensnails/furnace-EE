import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { Skeleton } from 'antd';
import { Button, Card, Input, Modal, Select, Space, Tabs, Tag, Typography } from 'antd';
import SectionTitle from '../components/SectionTitle';
import { Toast } from '../lib/toast';
import { EditOutlined as IconEdit, HistoryOutlined as IconHistory } from '@ant-design/icons';
import { displayJson, humanTime, readableFieldPath } from '../lib/format';
import { DETAIL_TABS, eventName, statusTone } from '../lib/constants';
import { errorText, isAbortError } from '../lib/api';
import { RecordsTable } from '../components/RecordsTable';
import { HardwareView, NetworkView, OverviewView, SerialTable, SoftwareView, TelemetryView } from './device/DetailViews';

const { Text } = Typography;

const TAB_LIMITS = { recent: 120, hours6: 720, retained: 2000 };

export default function DeviceDetail({ api, onRefresh, onDeleted, current, details, tab: requestedTab, onTabChange }) {
  const tab = DETAIL_TABS.some(([key]) => key === requestedTab) ? requestedTab : 'telemetry';
  const setTab = onTabChange;
  const [period, setPeriod] = useState('day');
  const [payload, setPayload] = useState(null);
  const [changes, setChanges] = useState([]);
  const [telemetry, setTelemetry] = useState([]);
  const [telemetryRange, setTelemetryRange] = useState('recent');
  const [network, setNetwork] = useState(null);
  const [events, setEvents] = useState([]);
  const [agnetStatus, setAgnetStatus] = useState(null);
  const [requesting, setRequesting] = useState(false);
  const [snapshotFrom, setSnapshotFrom] = useState('');
  const [snapshotTo, setSnapshotTo] = useState('');
  const [comparison, setComparison] = useState(null);
  const [note, setNote] = useState(current.note || '');
  const [assetCode, setAssetCode] = useState(current.asset_code || '');
  const [userName, setUserName] = useState(current.user_name || '');
  const [editOpen, setEditOpen] = useState(false);

  useEffect(() => { setNote(current.note || ''); }, [current.client_id, current.note]);
  useEffect(() => { setAssetCode(current.asset_code || ''); setUserName(current.user_name || ''); }, [current.client_id, current.asset_code, current.user_name]);
  // 展开快照历史不需要额外请求；useMemo 保持数组引用稳定，避免详情页重复拉取。
  const snapshots = useMemo(() => details?.snapshots || [], [details]);
  // 换设备时清空对比选择，避免沿用上一台设备的状态。
  useEffect(() => {
    setComparison(null);
    setSnapshotFrom('');
    setSnapshotTo('');
  }, [current.client_id]);

  // 静态资产类标签依赖最新快照；与实时/网络/事件的请求拆开，避免快照到达后重复拉取。
  useEffect(() => {
    if (!['hardware', 'serials', 'parts', 'software'].includes(tab)) return undefined;
    const latest = snapshots[0];
    if (!latest) { setPayload(null); setChanges([]); return undefined; }
    const controller = new AbortController();
    setRequesting(true);
    Promise.all([
      api(`/api/snapshots/${latest.id}`, { signal: controller.signal }),
      api(`/api/clients/${encodeURIComponent(current.client_id)}/changes`, { signal: controller.signal }),
    ]).then(([snapshot, history]) => {
      if (controller.signal.aborted) return;
      setPayload(snapshot.payload);
      setChanges(history.changes || []);
    }).catch((error) => {
      if (!controller.signal.aborted && !isAbortError(error)) Toast.error({ content: errorText(error) });
    }).finally(() => { if (!controller.signal.aborted) setRequesting(false); });
    return () => { controller.abort(); setRequesting(false); };
  }, [api, current.client_id, snapshots, tab]);

  useEffect(() => {
    if (!['telemetry', 'network', 'events', 'overview'].includes(tab)) return undefined;
    const controller = new AbortController();
    setRequesting(true);
    const load = async () => {
      try {
        if (tab === 'telemetry') {
          const result = await api(`/api/clients/${encodeURIComponent(current.client_id)}/telemetry?limit=${TAB_LIMITS[telemetryRange]}`, { signal: controller.signal });
          if (!controller.signal.aborted) setTelemetry(result.samples || []);
        } else if (tab === 'network') {
          const result = await api(`/api/clients/${encodeURIComponent(current.client_id)}/network-statistics/samples?period=${period}`, { signal: controller.signal });
          if (!controller.signal.aborted) setNetwork(result);
        } else if (tab === 'events') {
          const result = await api(`/api/clients/${encodeURIComponent(current.client_id)}/events`, { signal: controller.signal });
          if (!controller.signal.aborted) setEvents(result.events || []);
        } else {
          const requests = [api(`/api/clients/${encodeURIComponent(current.client_id)}/telemetry?limit=1`, { signal: controller.signal })];
          if (current.client_kind === 'probe') requests.push(api(`/api/clients/${encodeURIComponent(current.client_id)}/agnet-status`, { signal: controller.signal }));
          const [telemetryResult, statusResult] = await Promise.all(requests);
          if (!controller.signal.aborted) { setTelemetry(telemetryResult.samples || []); setAgnetStatus(statusResult || null); }
        }
      } catch (error) {
        if (!controller.signal.aborted && !isAbortError(error)) Toast.error({ content: errorText(error) });
      } finally {
        if (!controller.signal.aborted) setRequesting(false);
      }
    };
    void load();
    return () => { controller.abort(); setRequesting(false); };
  }, [api, current.client_id, current.client_kind, period, tab, telemetryRange]);

  const saveInfo = useCallback(async () => {
    try {
      if (note !== (current.note || '')) {
        await api(`/api/admin/clients/${encodeURIComponent(current.client_id)}/note`, { method: 'PUT', json: { note } });
      }
      if (assetCode !== (current.asset_code || '') || userName !== (current.user_name || '')) {
        await api(`/api/admin/clients/${encodeURIComponent(current.client_id)}/asset-overrides`, { method: 'PUT', json: { asset_code: assetCode, user_name: userName } });
      }
      Toast.success({ content: '设备信息已保存' });
      setEditOpen(false);
      await onRefresh();
    } catch (error) { Toast.error({ content: errorText(error) }); }
  }, [api, assetCode, current.asset_code, current.client_id, current.note, current.user_name, note, onRefresh, userName]);

  const acceptAssetSuggestion = useCallback(async () => {
    try {
      await api(`/api/admin/clients/${encodeURIComponent(current.client_id)}/asset-suggestion/accept`, { method: 'POST' });
      Toast.success({ content: '已确认智能匹配并写入资产信息' });
      await onRefresh();
    } catch (error) { Toast.error({ content: errorText(error) }); }
  }, [api, current.client_id, onRefresh]);

  async function removeDevice() {
    try {
      await api(`/api/admin/clients/${encodeURIComponent(current.client_id)}`, { method: 'DELETE' });
      Toast.success({ content: '设备及历史记录已删除' });
      onDeleted();
      await onRefresh();
    } catch (error) { Toast.error({ content: errorText(error) }); }
  }

  async function exportSnapshot() {
    const latest = details?.snapshots?.[0];
    if (!latest) { Toast.warning({ content: '该设备暂无快照' }); return; }
    try {
      const data = await api(`/api/snapshots/${latest.id}`);
      const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement('a');
      anchor.href = url;
      anchor.download = `${current.note || current.hostname || current.client_id}-${latest.id}.json`;
      anchor.click();
      URL.revokeObjectURL(url);
    } catch (error) { Toast.error({ content: errorText(error) }); }
  }

  const needsSnapshot = ['hardware', 'serials', 'parts', 'software'].includes(tab);
  const firstLoad = requesting && (needsSnapshot ? !payload : tab === 'network' ? !network : tab === 'events' ? !events.length : !telemetry.length);

  return (
    <section className="device-detail-workspace">
      <div className="device-command-bar device-info-bar">
        <div className="device-info-item">
          <Text type="secondary" size="small">设备备注</Text>
          <b>{current.note || '未设置备注'}</b>
        </div>
        <div className="device-info-item">
          <Text type="secondary" size="small">使用人 / 资产编码</Text>
          <b>{current.user_name || '未登记使用人'} · {current.asset_code || '未登记资产编码'}</b>
        </div>
        <Space.Compact className="device-command-actions">
          <Button icon={<IconEdit />} onClick={() => setEditOpen(true)}>编辑信息</Button>
          <Button icon={<IconHistory />} onClick={exportSnapshot}>导出快照</Button>
          <Button type="danger" onClick={() => Modal.confirm({
            title: '删除设备及历史',
            content: `确定删除“${current.note || current.hostname || current.client_id}”及其全部快照和遥测吗？`,
            okButtonProps: { danger: true },
            onOk: removeDevice,
          })}>删除设备</Button>
        </Space.Compact>
      </div>
      <Modal
        title="编辑设备信息"
        open={editOpen}
        onOk={() => void saveInfo()}
        onCancel={() => {
          setEditOpen(false);
          setNote(current.note || '');
          setAssetCode(current.asset_code || '');
          setUserName(current.user_name || '');
        }}
        okText="保存"
        cancelText="取消"
      >
        <div className="field-stack">
          <label htmlFor="device-note">设备备注</label>
          <Input id="device-note" value={note} onChange={(event) => setNote(event.target.value)} placeholder="备注名（可选）" />
        </div>
        <div className="field-stack">
          <label htmlFor="device-user">使用人</label>
          <Input id="device-user" value={userName} onChange={(event) => setUserName(event.target.value)} placeholder="使用人" />
        </div>
        <div className="field-stack">
          <label htmlFor="device-asset">资产编码</label>
          <Input id="device-asset" value={assetCode} onChange={(event) => setAssetCode(event.target.value)} placeholder="资产编码" />
        </div>
      </Modal>
      <div className="detail-navigation">
        <Tabs className="detail-tabs" type="button" size="small" activeKey={tab} onChange={setTab} items={DETAIL_TABS.map(([key, label]) => ({ key, label }))} />
      </div>
      {firstLoad ? <Skeleton active paragraph={{ rows: 6 }} /> : tab === 'network' ? (
        <NetworkView data={network} period={period} setPeriod={setPeriod} loading={requesting} />
      ) : (
        <>
          {tab === 'overview' && <OverviewView current={current} snapshots={snapshots} agnetStatus={agnetStatus} telemetry={telemetry.at(-1)?.payload} onAcceptSuggestion={() => Modal.confirm({
            title: '确认智能资产匹配',
            content: `将候选资产“${current.asset_suggestion_code || '—'}”关联到当前设备。确认后会保存为本地资产信息。`,
            okText: '确认关联',
            cancelText: '取消',
            onOk: acceptAssetSuggestion,
          })} />}
          {tab === 'hardware' && <HardwareView hardware={payload?.hardware} />}
          {tab === 'serials' && <SerialTable serials={payload?.serials} assetCode={current.asset_code} matchedSerial={current.asset_matched_serial} />}
          {tab === 'parts' && (
            <RecordsTable
              title="部件更换记录"
              columns={[
                { title: '项目', dataIndex: 'path', render: readableFieldPath },
                { title: '类型', dataIndex: 'kind', render: (v) => <Tag>{({ added: '新增', removed: '移除', changed: '变更' })[v] || v}</Tag> },
                { title: '变更前', dataIndex: 'before', render: displayJson },
                { title: '变更后', dataIndex: 'after', render: displayJson },
                { title: '快照版本', dataIndex: 'snapshot_id', render: (v) => `#${v}` },
                { title: '发生时间', dataIndex: 'uploaded_at', render: humanTime },
              ]}
              records={changes}
              empty="暂无部件变更记录"
            />
          )}
          {tab === 'telemetry' && <TelemetryView samples={telemetry} range={telemetryRange} setRange={setTelemetryRange} />}
          {tab === 'software' && <SoftwareView hardware={payload?.hardware} />}
          {tab === 'events' && (
            <RecordsTable
              title="设备事件"
              columns={[{ title: '类型', dataIndex: 'kind', render: (v) => <Tag color={statusTone(v)}>{eventName(v)}</Tag> }, { title: '发生时间', dataIndex: 'occurred_at', render: humanTime }]}
              records={events}
              empty="暂无设备事件"
            />
          )}
          {tab === 'history' && (
            <Card className="inner-card">
              <div className="card-toolbar">
                <div className="card-title-inline"><SectionTitle>快照历史</SectionTitle> <Text type="secondary">{snapshots.length}</Text></div>
                <Space wrap>
                  <Select value={snapshotFrom} placeholder="选择基准版本" onChange={setSnapshotFrom} options={snapshots.map((item) => ({ value: String(item.id), label: `#${item.id} · ${humanTime(item.uploaded_at)}` }))} aria-label="基准版本" />
                  <Select value={snapshotTo} placeholder="选择对比版本" onChange={setSnapshotTo} options={snapshots.map((item) => ({ value: String(item.id), label: `#${item.id} · ${humanTime(item.uploaded_at)}` }))} aria-label="对比版本" />
                  <Button
                    disabled={!snapshotFrom || !snapshotTo || snapshotFrom === snapshotTo}
                    onClick={async () => {
                      try { setComparison(await api(`/api/compare?from=${snapshotFrom}&to=${snapshotTo}`)); }
                      catch (error) { Toast.error({ content: errorText(error) }); }
                    }}
                  >比较快照</Button>
                </Space>
              </div>
              <RecordsTable title="版本" columns={[{ title: '版本', dataIndex: 'id', render: (v) => `#${v}` }, { title: '客户端版本', dataIndex: 'app_version' }, { title: '上传时间', dataIndex: 'uploaded_at', render: humanTime }, { title: '部件变更', dataIndex: 'change_count' }, { title: '重复快照', dataIndex: 'duplicate', render: (v) => v ? '是' : '否' }]} records={snapshots} empty="设备尚无快照" />
              {comparison && <RecordsTable title="版本差异" columns={[{ title: '路径', dataIndex: 'path' }, { title: '变更', dataIndex: 'kind' }, { title: '之前', dataIndex: 'before', render: displayJson }, { title: '之后', dataIndex: 'after', render: displayJson }]} records={comparison.changes || []} empty="两个版本没有差异" />}
            </Card>
          )}
        </>
      )}
    </section>
  );
}
