import { useCallback, useEffect, useMemo, useState } from 'react';
import { Skeleton } from 'antd';
import { Alert, Button, Card, Dropdown, Input, Modal, Select, Space, Tabs, Tag, Typography } from 'antd';
import SectionTitle from '../components/SectionTitle';
import { Toast } from '../lib/toast';
import { ArrowLeftOutlined, EditOutlined as IconEdit, HistoryOutlined as IconHistory, MoreOutlined } from '@ant-design/icons';
import { displayJson, humanTime, readableFieldPath } from '../lib/format';
import { DETAIL_TABS, eventName, statusTone } from '../lib/constants';
import { errorText, isAbortError } from '../lib/api';
import { isOnline } from '../lib/device';
import { RecordsTable } from '../components/RecordsTable';
import PageHeader from '../components/PageHeader';
import { HardwareView, NetworkView, OverviewView, SerialTable, SoftwareView, TelemetryView } from './device/DetailViews';
import LinkageView from './device/LinkageView';

const { Text } = Typography;

const TAB_LIMITS = { recent: 120, hours6: 720, retained: 2000 };
export default function DeviceDetail({ api, onRefresh, onReloadDetails, onDeleted, onBack, current, details, tab: requestedTab, onTabChange, onOpenAssets }: any) {
  const tab = DETAIL_TABS.some(([key]) => key === requestedTab) ? requestedTab : 'overview';
  const setTab = onTabChange;
  const [period, setPeriod] = useState('day');
  const [payload, setPayload] = useState<any>(null);
  const [changes, setChanges] = useState<any[]>([]);
  const [snapshotError, setSnapshotError] = useState('');
  const [changesError, setChangesError] = useState('');
  const [telemetry, setTelemetry] = useState<any[]>([]);
  const [telemetryBackfill, setTelemetryBackfill] = useState<any[]>([]);
  const [telemetryRange, setTelemetryRange] = useState('recent');
  const [network, setNetwork] = useState<any>(null);
  const [events, setEvents] = useState<any[]>([]);
  const [agnetStatus, setAgnetStatus] = useState<any>(null);
  const [requesting, setRequesting] = useState(false);
  const [snapshotFrom, setSnapshotFrom] = useState('');
  const [snapshotTo, setSnapshotTo] = useState('');
  const [comparison, setComparison] = useState<any>(null);
  const [note, setNote] = useState(current.note || '');
  const [assetCode, setAssetCode] = useState(current.asset_code || '');
  const [userName, setUserName] = useState(current.user_name || '');
  const [editOpen, setEditOpen] = useState(false);
  const [assetParts, setAssetParts] = useState<any[]>([]);
  const [softwareRefresh, setSoftwareRefresh] = useState<{ state: 'idle' | 'working' | 'done' | 'error'; message?: string }>({ state: 'idle' });

  useEffect(() => { setNote(current.note || ''); }, [current.client_id, current.note]);
  useEffect(() => { setAssetCode(current.asset_code || ''); setUserName(current.user_name || ''); }, [current.client_id, current.asset_code, current.user_name]);
  useEffect(() => {
    setAssetParts([]);
    if (tab !== 'serials') return undefined;
    const controller = new AbortController();
    api('/api/admin/assets/components', { signal: controller.signal }).then((result) => {
      if (!controller.signal.aborted) setAssetParts((result.items || []).filter((item) => item.client_id === current.client_id));
    }).catch((error) => { if (!controller.signal.aborted && !isAbortError(error)) Toast.warning({ content: '暂时无法读取部件资产关联，请前往资产管理重试' }); });
    return () => controller.abort();
  }, [api, current.client_id, tab]);
  // 展开快照历史不需要额外请求；useMemo 保持数组引用稳定，避免详情页重复拉取。
  const snapshots = useMemo(() => details?.snapshots || [], [details]);
  // 换设备时清空对比选择，避免沿用上一台设备的状态。
  useEffect(() => {
    setComparison(null);
    setSnapshotFrom('');
    setSnapshotTo('');
    setSoftwareRefresh({ state: 'idle' });
  }, [current.client_id]);

  // 静态资产类标签依赖最新快照；与实时/网络/事件的请求拆开，避免快照到达后重复拉取。
  useEffect(() => {
    if (!['hardware', 'serials', 'parts', 'software'].includes(tab)) return undefined;
    const latest = snapshots[0];
    if (!latest) { setPayload(null); setChanges([]); return undefined; }
    const controller = new AbortController();
    setRequesting(true);
    setPayload(null);
    setChanges([]);
    setSnapshotError('');
    setChangesError('');
    Promise.allSettled([
      api(`/api/snapshots/${latest.id}`, { signal: controller.signal }),
      api(`/api/clients/${encodeURIComponent(current.client_id)}/changes`, { signal: controller.signal }),
    ]).then(([snapshot, history]) => {
      if (controller.signal.aborted) return;
      if (snapshot.status === 'fulfilled') setPayload(snapshot.value.payload);
      else if (!isAbortError(snapshot.reason)) setSnapshotError(errorText(snapshot.reason));
      if (history.status === 'fulfilled') setChanges(history.value.changes || []);
      else if (!isAbortError(history.reason)) setChangesError(errorText(history.reason));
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
          if (!controller.signal.aborted) { setTelemetry(result.samples || []); setTelemetryBackfill(result.backfill || []); }
        } else if (tab === 'network') {
          const result = await api(`/api/clients/${encodeURIComponent(current.client_id)}/network-statistics/samples?period=${period}`, { signal: controller.signal });
          if (!controller.signal.aborted) setNetwork(result);
        } else if (tab === 'events') {
          const result = await api(`/api/clients/${encodeURIComponent(current.client_id)}/events`, { signal: controller.signal });
          if (!controller.signal.aborted) setEvents(result.events || []);
        } else {
          if (current.client_kind === 'probe') {
            const statusResult = await api(`/api/clients/${encodeURIComponent(current.client_id)}/agnet-status`, { signal: controller.signal });
            if (!controller.signal.aborted) setAgnetStatus(statusResult || null);
          } else if (!controller.signal.aborted) setAgnetStatus(null);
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

  async function refreshSoftware() {
    if (softwareRefresh.state === 'working') return;
    const clientId = current.client_id;
    setSoftwareRefresh({ state: 'working', message: '' });
    try {
      const created = await api('/api/admin/tasks', { method: 'POST', json: { kind: 'collect', client_ids: [clientId] } });
      const deadline = Date.now() + 90_000;
      let target: any = null;
      while (Date.now() < deadline) {
        await new Promise((resolve) => setTimeout(resolve, 3000));
        if (current.client_id !== clientId) return;
        const result = await api(`/api/admin/tasks/${created.id}/targets`);
        target = (result.targets || []).find((item: any) => item.client_id === clientId);
        if (target && ['done', 'failed'].includes(target.status)) break;
      }
      if (target?.status === 'done') {
        // 采集端处理任务后约 1 秒才上传新快照，稍等片刻再刷新详情，确保读到刚生成的清单。
        await new Promise((resolve) => setTimeout(resolve, 1500));
        if (current.client_id !== clientId) return;
        setSoftwareRefresh({ state: 'done', message: '软件清单已刷新' });
        await Promise.allSettled([Promise.resolve(onRefresh?.()), Promise.resolve(onReloadDetails?.())]);
      } else if (target?.status === 'failed') {
        setSoftwareRefresh({ state: 'error', message: `采集端执行失败：${target.result || '请稍后重试'}` });
      } else if (current.client_id === clientId) {
        setSoftwareRefresh({ state: 'error', message: '采集端暂未响应（可能离线或版本过旧）；任务已排队，设备上线后会自动执行。' });
      }
    } catch (error) {
      if (current.client_id === clientId) setSoftwareRefresh({ state: 'error', message: errorText(error) });
    }
  }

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
  const firstLoad = requesting && (needsSnapshot ? !payload : tab === 'network' ? !network : tab === 'events' ? !events.length : tab === 'telemetry' ? !telemetry.length : tab === 'overview' && current.client_kind === 'probe' && !agnetStatus);

  return (
    <section className="device-detail-workspace device-detail-page">
      <PageHeader
        overline="DEVICE DETAILS"
        title={current.note || current.hostname || '设备详情'}
        description={[current.hostname, current.manufacturer, current.model].filter(Boolean).join(' · ') || '设备信息待采集'}
        extra={<Space wrap><Tag color={isOnline(current) ? 'green' : 'default'}>{isOnline(current) ? '在线' : '离线'}</Tag><Button icon={<ArrowLeftOutlined />} onClick={onBack}>返回设备列表</Button></Space>}
      />
      <div className="device-command-bar device-info-bar">
        <div className="device-info-item">
          <Text type="secondary">设备备注</Text>
          <b>{current.note || '未设置备注'}</b>
        </div>
        <div className="device-info-item">
          <Text type="secondary">使用人 / 资产编码</Text>
          <b>{current.user_name || '未登记使用人'} · {current.asset_code || '未登记资产编码'}</b>
        </div>
        <div className="device-info-item">
          <Text type="secondary">最近上报 / 客户端版本</Text>
          <b>{humanTime(current.last_seen)} · {current.app_version || '版本未知'}</b>
        </div>
        <Space.Compact className="device-command-actions">
          <Button icon={<IconEdit />} onClick={() => setEditOpen(true)}>编辑信息</Button>
          <Button icon={<IconHistory />} onClick={exportSnapshot}>导出快照</Button>
          <Dropdown trigger={['click']} menu={{ items: [{ key: 'delete', danger: true, label: '删除设备' }], onClick: () => Modal.confirm({
            title: '删除设备及历史',
            content: `确定删除“${current.note || current.hostname || current.client_id}”及其全部快照和遥测吗？`,
            okButtonProps: { danger: true },
            onOk: removeDevice,
          }) }}><Button icon={<MoreOutlined />} aria-label="更多设备操作">更多</Button></Dropdown>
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
        <Tabs className="detail-tabs" type="line" size="small" aria-label="设备详情" activeKey={tab} onChange={setTab} items={DETAIL_TABS.map(([key, label]) => ({ key, label }))} />
      </div>
      {firstLoad ? <Skeleton active paragraph={{ rows: 6 }} /> : snapshotError && ['hardware', 'serials', 'software'].includes(tab) ? <Alert type="error" showIcon title="快照读取失败" description={snapshotError} /> : changesError && tab === 'parts' ? <Alert type="error" showIcon title="部件变更读取失败" description={changesError} /> : tab === 'network' ? (
        <NetworkView data={network} period={period} setPeriod={setPeriod} loading={requesting} />
      ) : (
        <>
          {tab === 'overview' && <OverviewView current={current} snapshots={snapshots} agnetStatus={agnetStatus} onOpenAssets={onOpenAssets} />}
          {tab === 'linkage' && <LinkageView api={api} clientId={current.client_id} onRefresh={onRefresh} />}
          {tab === 'hardware' && <HardwareView hardware={payload?.hardware} />}
          {tab === 'serials' && <><Alert type="info" showIcon title="部件资产关联" description="已确认关联来自资产同步，历史设备级记录仅供参考。" action={<Button onClick={() => onOpenAssets?.(current.client_id)}>核对资产</Button>} /><SerialTable serials={payload?.serials} assetCode={current.asset_code} matchedSerial={current.asset_matched_serial} componentLinks={assetParts} /></>}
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
          {tab === 'telemetry' && <TelemetryView samples={telemetry} backfill={telemetryBackfill} range={telemetryRange} setRange={setTelemetryRange} current={current} />}
          {tab === 'software' && (
            <SoftwareView
              hardware={payload?.hardware}
              refresh={current.client_kind === 'probe' ? {
                state: softwareRefresh.state,
                message: softwareRefresh.message,
                disabled: requesting,
                onRefresh: () => { void refreshSoftware(); },
                onClose: () => setSoftwareRefresh({ state: 'idle' }),
              } : undefined}
            />
          )}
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
