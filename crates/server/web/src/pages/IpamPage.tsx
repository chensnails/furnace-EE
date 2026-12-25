import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Alert, Button, Card, Skeleton, Space, Tabs, Tag } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import PageHeader from '../components/PageHeader';
import { errorText, isAbortError } from '../lib/api';
import { Toast } from '../lib/toast';
import { usePolling } from '../hooks/usePolling';
import OverviewTab from './ipam/OverviewTab';
import NetworksTab from './ipam/NetworksTab';
import DiscoveryTab from './ipam/DiscoveryTab';
import AddressesTab from './ipam/AddressesTab';
import ProbeTab from './ipam/ProbeTab';
import PoliciesTab from './ipam/PoliciesTab';
import type {
  DeviceLite,
  IpamCapacityAlert,
  IpamConflict,
  IpamDashboard,
  IpamNetwork,
  IpamOverlap,
  IpamScanTask,
  IpamSchedule,
  IpamThreshold,
} from './ipam/types';

type TabKey = 'overview' | 'networks' | 'discovery' | 'addresses' | 'probe' | 'policies';
const TAB_KEYS: TabKey[] = ['overview', 'networks', 'discovery', 'addresses', 'probe', 'policies'];

function normalizeMac(value?: string): string {
  return String(value || '').trim().toLowerCase().replace(/-/g, ':');
}

export default function IpamPage({ api, devices, onOpenDevice, onOpenAccess, params = {} }: any) {
  const tabParam = TAB_KEYS.includes(params?.tab) ? (params.tab as TabKey) : null;
  const searchParam = String(params?.search || params?.address || '').trim();
  const [tab, setTab] = useState<TabKey>(() => tabParam || 'overview');
  const [version, setVersion] = useState(0);
  const [dashboard, setDashboard] = useState<IpamDashboard | null>(null);
  const [networks, setNetworks] = useState<IpamNetwork[]>([]);
  const [thresholds, setThresholds] = useState<IpamThreshold[]>([]);
  const [alerts, setAlerts] = useState<IpamCapacityAlert[]>([]);
  const [conflicts, setConflicts] = useState<IpamConflict[]>([]);
  const [overlaps, setOverlaps] = useState<IpamOverlap[]>([]);
  const [schedules, setSchedules] = useState<IpamSchedule[]>([]);
  const [tasks, setTasks] = useState<IpamScanTask[]>([]);
  const [baseLoading, setBaseLoading] = useState(true);
  const [baseError, setBaseError] = useState('');
  const [addressNetwork, setAddressNetwork] = useState('all');
  const [scanSaving, setScanSaving] = useState(false);
  const [activeTask, setActiveTask] = useState<IpamScanTask | null>(null);
  const activeTaskIdRef = useRef<number | null>(null);
  activeTaskIdRef.current = activeTask?.id ?? null;
  const handledTasksRef = useRef<Set<number>>(new Set());

  const refreshAll = useCallback(() => setVersion((value) => value + 1), []);

  useEffect(() => {
    const controller = new AbortController();
    let alive = true;
    setBaseLoading(true);
    Promise.all([
      api('/api/admin/ipam/dashboard', { signal: controller.signal }),
      api('/api/admin/ipam/networks', { signal: controller.signal }),
      api('/api/admin/ipam/thresholds', { signal: controller.signal }),
      api('/api/admin/ipam/alerts/capacity', { signal: controller.signal }),
      api('/api/admin/ipam/addresses/conflicts', { signal: controller.signal }),
      api('/api/admin/ipam/networks/overlaps', { signal: controller.signal }),
      api('/api/admin/ipam/scan/schedules', { signal: controller.signal }),
      api('/api/admin/ipam/scan/tasks?limit=50', { signal: controller.signal }),
    ])
      .then(([dash, networkList, thresholdList, alertList, conflictList, overlapList, scheduleList, taskList]) => {
        if (!alive) return;
        setDashboard(dash || null);
        setNetworks(Array.isArray(networkList?.items) ? networkList.items : []);
        setThresholds(Array.isArray(thresholdList) ? thresholdList : []);
        setAlerts(Array.isArray(alertList) ? alertList : []);
        setConflicts(Array.isArray(conflictList) ? conflictList : []);
        setOverlaps(Array.isArray(overlapList) ? overlapList : []);
        setSchedules(Array.isArray(scheduleList) ? scheduleList : []);
        setTasks(Array.isArray(taskList) ? taskList : []);
        setBaseError('');
      })
      .catch((reason) => {
        if (alive && !isAbortError(reason)) setBaseError(errorText(reason));
      })
      .finally(() => {
        if (alive) setBaseLoading(false);
      });
    return () => {
      alive = false;
      controller.abort();
    };
  }, [api, version]);

  // 深链参数（tab / search / address）变化时切换到目标标签；用户手动切换标签不写回 URL，因此不会被覆盖。
  const deepLinkKey = `${tabParam || ''}|${searchParam}`;
  useEffect(() => {
    if (tabParam) setTab(tabParam);
  }, [deepLinkKey]); // eslint-disable-line react-hooks/exhaustive-deps

  // 当前选中的地址筛选网段被删除后回到全部网段。
  useEffect(() => {
    if (addressNetwork !== 'all' && networks.length && !networks.some((item) => String(item.id) === addressNetwork)) {
      setAddressNetwork('all');
    }
  }, [networks, addressNetwork]);

  const applyTaskDetail = useCallback((detail: IpamScanTask) => {
    setActiveTask(detail);
    const status = detail?.status;
    if (!detail?.id || (status !== 'done' && status !== 'failed')) return;
    if (handledTasksRef.current.has(detail.id)) return;
    handledTasksRef.current.add(detail.id);
    if (status === 'done') {
      Toast.success({
        content: `探测完成：${detail.cidr || ''} 在线 ${detail.online ?? 0} 台，未响应 ${detail.idle ?? 0} 台${detail.skipped ? `，跳过 ${detail.skipped} 台` : ''}`,
      });
    } else {
      Toast.error({ content: `探测失败：${detail.error || '未知错误'}` });
    }
    refreshAll();
  }, [refreshAll]);

  const pollingEnabled = !baseLoading && (
    Boolean(activeTask && (activeTask.status === 'queued' || activeTask.status === 'running')) ||
    tasks.some((item) => item.status === 'queued' || item.status === 'running')
  );

  usePolling(async () => {
    try {
      const taskList = await api('/api/admin/ipam/scan/tasks?limit=50');
      if (Array.isArray(taskList)) setTasks(taskList);
      const activeId = activeTaskIdRef.current;
      if (activeId) {
        const detail = await api(`/api/admin/ipam/scan/tasks/${activeId}`);
        if (detail?.id) applyTaskDetail(detail);
      }
      return true;
    } catch {
      return false;
    }
  }, { intervalMs: 1500, enabled: pollingEnabled });

  const startScan = useCallback(async (networkId: number, maxHosts: number): Promise<boolean> => {
    setScanSaving(true);
    try {
      const result = await api(`/api/admin/ipam/networks/${networkId}/scan/async?max_hosts=${maxHosts}`, { method: 'POST' });
      const taskId = Number(result?.task_id);
      if (!taskId) throw new Error('服务端未返回探测任务编号');
      const network = networks.find((item) => item.id === networkId);
      setActiveTask({
        id: taskId,
        network_id: networkId,
        cidr: network?.cidr || '',
        status: 'queued',
        total: 0,
        scanned: 0,
        online: 0,
        idle: 0,
        skipped: 0,
        truncated: false,
        results: [],
        progress: 0,
        created_at: new Date().toISOString(),
      });
      setTab('probe');
      Toast.info({ content: '探测任务已开始，完成后自动刷新地址状态' });
      const taskList = await api('/api/admin/ipam/scan/tasks?limit=50');
      if (Array.isArray(taskList)) setTasks(taskList);
      return true;
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
      return false;
    } finally {
      setScanSaving(false);
    }
  }, [api, networks]);

  const { byIp, byMac } = useMemo(() => {
    const ipIndex = new Map<string, DeviceLite>();
    const macIndex = new Map<string, DeviceLite>();
    for (const device of (devices || []) as DeviceLite[]) {
      for (const ip of device.ip_addresses || []) {
        const key = String(ip || '').trim();
        if (key && !ipIndex.has(key)) ipIndex.set(key, device);
      }
      for (const mac of device.mac_addresses || []) {
        const key = normalizeMac(mac);
        if (key && !macIndex.has(key)) macIndex.set(key, device);
      }
    }
    return { byIp: ipIndex, byMac: macIndex };
  }, [devices]);

  const findDevice = useCallback((address: string, mac?: string) => {
    const matched = byIp.get(address);
    if (matched) return matched;
    const key = normalizeMac(mac);
    return key ? byMac.get(key) : undefined;
  }, [byIp, byMac]);

  function goTab(next: TabKey, networkId?: number) {
    if (next === 'addresses' && networkId != null) setAddressNetwork(String(networkId));
    setTab(next);
  }

  const header = (
    <PageHeader
      overline="IP ADDRESS MANAGEMENT"
      title="IP 管理"
      description="统一管理网段与地址分配、在线探测、容量阈值；数据存放在本服务数据库中，沿用管理端登录鉴权。"
      extra={
        <Space wrap size={8}>
          {dashboard && <Tag color="blue">{dashboard.networks} 个网段</Tag>}
          {dashboard && <Tag>{dashboard.addresses} 个地址</Tag>}
          <Button icon={<ReloadOutlined />} loading={baseLoading} onClick={refreshAll}>刷新</Button>
        </Space>
      }
    />
  );

  if (baseLoading && !dashboard && !baseError) {
    return (
      <>
        {header}
        <Card className="inner-card"><Skeleton active paragraph={{ rows: 6 }} /></Card>
      </>
    );
  }

  return (
    <>
      {header}
      {baseError && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取 IP 管理数据"
          description={baseError}
          action={<Button size="small" onClick={refreshAll}>重试</Button>}
        />
      )}
      <Tabs
        className="ipam-tabs"
        activeKey={tab}
        onChange={(key) => setTab(key as TabKey)}
        items={[
          {
            key: 'overview',
            label: '总览',
            children: (
              <OverviewTab
                dashboard={dashboard || ({} as IpamDashboard)}
                networks={networks}
                thresholds={thresholds}
                alerts={alerts}
                conflicts={conflicts}
                tasks={tasks}
                onGoTab={(next, networkId) => goTab(next as TabKey, networkId)}
              />
            ),
          },
          {
            key: 'networks',
            label: '网段管理',
            children: (
              <NetworksTab
                api={api}
                networks={networks}
                thresholds={thresholds}
                overlaps={overlaps}
                onChanged={refreshAll}
                onOpenAddresses={(networkId) => goTab('addresses', networkId)}
                onScan={startScan}
                scanSaving={scanSaving}
              />
            ),
          },
          {
            key: 'discovery',
            label: 'NMS 网段发现',
            children: (
              <DiscoveryTab
                api={api}
                networks={networks}
                onChanged={refreshAll}
              />
            ),
          },
          {
            key: 'addresses',
            label: 'IP 地址',
            children: (
              <AddressesTab
                api={api}
                networks={networks}
                networkId={addressNetwork}
                onNetworkChange={setAddressNetwork}
                version={version}
                conflicts={conflicts}
                findDevice={findDevice}
                onOpenDevice={onOpenDevice}
                onOpenAccess={onOpenAccess}
                search={searchParam}
                onChanged={refreshAll}
              />
            ),
          },
          {
            key: 'probe',
            label: '探测中心',
            children: (
              <ProbeTab
                api={api}
                networks={networks}
                tasks={tasks}
                activeTask={activeTask}
                scanSaving={scanSaving}
                onStartScan={startScan}
                onRefresh={refreshAll}
              />
            ),
          },
          {
            key: 'policies',
            label: '容量与策略',
            children: (
              <PoliciesTab
                api={api}
                networks={networks}
                thresholds={thresholds}
                schedules={schedules}
                onChanged={refreshAll}
              />
            ),
          },
        ]}
      />
    </>
  );
}
