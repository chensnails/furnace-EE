import { useCallback, useEffect, useRef, useState } from 'react';
import type { ApiClient } from '../lib/api';
import { errorText, isAbortError } from '../lib/api';
import { Toast } from '../lib/toast';
import { usePolling } from './usePolling';

// 每个页面实际需要的数据：切换页面后只轮询当前页需要的接口。
export const DATA_NEEDS: Record<string, string[]> = {
  subsystems: [],
  devices: ['clients', 'alerts', 'groups', 'tags'],
  alerts: ['alerts', 'events'],
  operations: ['clients'],
  agents: [],
  identity: ['clients'],
  assets: ['clients'],
  ipam: ['clients'],
  nms: [],
};

type Device = Record<string, any>;
type Loaders = Record<string, () => Promise<any>>;

export interface ServerDataOptions {
  api: ApiClient;
  active: string;
  credentials: string;
  selectedId: string;
}

/** 统一管理服务端列表/告警/事件/分组标签/详情的加载、轮询、连接状态与取消。 */
export function useServerData({ api, active, credentials, selectedId }: ServerDataOptions) {
  const [devices, setDevices] = useState<Device[]>([]);
  const [alerts, setAlerts] = useState<any[]>([]);
  const [events, setEvents] = useState<any[]>([]);
  const [groups, setGroups] = useState<any[]>([]);
  const [tags, setTags] = useState<any[]>([]);
  const [details, setDetails] = useState<any>(null);
  const [snapshotMatches, setSnapshotMatches] = useState<Set<string>>(() => new Set());
  const [searchingSnapshots, setSearchingSnapshots] = useState(false);
  const [connection, setConnection] = useState('connecting');
  const [lastError, setLastError] = useState('');
  const [refreshing, setRefreshing] = useState(false);
  const [refreshAt, setRefreshAt] = useState<Date | null>(null);
  const abortRef = useRef<AbortController | null>(null);

  const refresh = useCallback(async (silent = false) => {
    if (!credentials) return true;
    const needs = DATA_NEEDS[active] || [];
    if (!needs.length) return true;
    if (!silent) setRefreshing(true);
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    try {
      const loaders: Loaders = {
        clients: () => api('/api/clients', { signal: controller.signal }),
        alerts: () => api('/api/alerts', { signal: controller.signal }),
        events: () => api('/api/events', { signal: controller.signal }),
        groups: () => api('/api/admin/groups', { signal: controller.signal }),
        tags: () => api('/api/admin/tags', { signal: controller.signal }),
      };
      const result = Object.fromEntries(await Promise.all(needs.map(async (key) => [key, await loaders[key]()])));
      if (controller.signal.aborted) return false;
      const nextGroups = Array.isArray(result.groups?.groups) ? result.groups.groups : null;
      const nextTags = Array.isArray(result.tags?.tags) ? result.tags.tags : null;
      if (nextGroups) setGroups(nextGroups);
      if (nextTags) setTags(nextTags);
      if (result.clients) {
        const raw: Device[] = Array.isArray(result.clients.clients) ? result.clients.clients : [];
        setDevices((previous) => {
          const byId = new Map(previous.map((device) => [device.client_id, device]));
          const incoming: Device[] = raw.map((device) => {
            const existing = byId.get(device.client_id);
            const sourceGroups = nextGroups ?? existing?.groups ?? [];
            const sourceTags = nextTags ?? existing?.tags ?? [];
            return {
              ...device,
              groups: sourceGroups.filter((item: any) => (item.client_ids || []).includes(device.client_id)),
              tags: sourceTags.filter((item: any) => (item.client_ids || []).includes(device.client_id)),
            };
          });
          if (!previous.length) return incoming;
          const incomingById = new Map(incoming.map((device) => [device.client_id, device]));
          const stable = previous.map((device) => incomingById.get(device.client_id)).filter(Boolean) as Device[];
          const known = new Set(previous.map((device) => device.client_id));
          return [...stable, ...incoming.filter((device) => !known.has(device.client_id))];
        });
      }
      if (result.alerts) setAlerts(Array.isArray(result.alerts.alerts) ? result.alerts.alerts : []);
      if (result.events) setEvents(Array.isArray(result.events.events) ? result.events.events : []);
      setRefreshAt(new Date());
      setConnection('ok');
      setLastError('');
      return true;
    } catch (error) {
      if (isAbortError(error)) return false;
      // 轮询失败保持静默，避免网络抖动时每 30 秒弹一次提示；手动刷新仍会提示。
      setConnection('error');
      setLastError(errorText(error));
      if (!silent) Toast.error({ content: errorText(error) });
      return false;
    } finally {
      if (!silent) setRefreshing(false);
    }
  }, [active, api, credentials]);

  useEffect(() => { if (credentials) void refresh(false); }, [credentials, active, refresh]);
  usePolling(() => refresh(true), { enabled: Boolean(credentials) && (DATA_NEEDS[active] || []).length > 0, intervalMs: 30_000 });
  useEffect(() => () => abortRef.current?.abort(), []);

  useEffect(() => {
    if (!selectedId || !credentials) { setDetails(null); return undefined; }
    const controller = new AbortController();
    setDetails(null);
    api(`/api/clients/${encodeURIComponent(selectedId)}`, { signal: controller.signal })
      .then((result) => { if (!controller.signal.aborted) setDetails(result); })
      .catch((error) => { if (!controller.signal.aborted && !isAbortError(error)) Toast.error({ content: errorText(error) }); });
    return () => controller.abort();
  }, [api, credentials, selectedId]);

  const reset = useCallback(() => {
    abortRef.current?.abort();
    setDevices([]);
    setAlerts([]);
    setEvents([]);
    setGroups([]);
    setTags([]);
    setDetails(null);
    setSnapshotMatches(new Set());
    setConnection('connecting');
    setLastError('');
    setRefreshAt(null);
  }, []);

  return {
    devices, setDevices, alerts, events, groups, tags, details, setDetails,
    snapshotMatches, setSnapshotMatches, searchingSnapshots, setSearchingSnapshots,
    connection, lastError, refreshing, refreshAt, refresh, reset,
  };
}
