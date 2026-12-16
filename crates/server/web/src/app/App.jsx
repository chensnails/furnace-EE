import React, { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { App as AntdApp, Badge, Button, ConfigProvider, Dropdown, Layout, Menu, Select, Tag, Typography, theme as antdTheme } from 'antd';
import {
  BellOutlined as IconBell, CloudOutlined as IconCloud, DeploymentUnitOutlined as IconCommand,
  DesktopOutlined as IconDesktop, IdcardOutlined as IconIdentity, MoreOutlined as IconMore,
  RadarChartOutlined as IconActivity, ReloadOutlined as IconRefresh,
} from '@ant-design/icons';
import AppErrorBoundary from './AppErrorBoundary';
import { PageSkeleton } from '../components/StateViews';
import { bindToast, Toast } from '../lib/toast';
import { THEME_KEY } from '../lib/constants';
import { applyThemeToDocument, buildAntdTheme, resolveTheme, THEME_OPTIONS } from '../theme/tokens';
import { createApiClient, credentialsRead, encodeCredentials, errorText, isAbortError, SESSION_KEY } from '../lib/api';
import { parseRoute, routeHref } from '../lib/router';
import { useMediaQuery } from '../hooks/useMediaQuery';
import { usePolling } from '../hooks/usePolling';
import LoginPage from '../pages/LoginPage';

const { Header, Sider, Content } = Layout;
const { Text } = Typography;

const DevicesPage = lazy(() => import('../pages/DevicesPage'));
const MonitoringPage = lazy(() => import('../pages/MonitoringPage'));
const OperationsPage = lazy(() => import('../pages/OperationsPage'));
const AgentsPage = lazy(() => import('../pages/AgentsPage'));
const IdentityPage = lazy(() => import('../pages/IdentityPage'));

// 每个页面实际需要的数据：切换页面后只轮询当前页需要的接口。
const DATA_NEEDS = {
  devices: ['clients', 'alerts', 'groups', 'tags'],
  alerts: ['alerts', 'events'],
  operations: ['clients'],
  agents: [],
  identity: ['clients'],
};

// 把 antd App 上下文里的 message 实例注入 Toast 模块，确保提示跟随当前主题。
function ToastBridge() {
  const { message } = AntdApp.useApp();
  useEffect(() => {
    bindToast({
      success: (content) => { void message.success(content); },
      error: (content) => { void message.error(content); },
      warning: (content) => { void message.warning(content); },
    });
  }, [message]);
  return null;
}

function useThemePreference() {
  const [preference, setPreference] = useState(() => {
    try { return localStorage.getItem(THEME_KEY) || localStorage.getItem('furnace-semi.theme') || 'glass'; }
    catch { return 'glass'; }
  });
  const prefersLight = useMediaQuery('(prefers-color-scheme: light)');
  const theme = resolveTheme(preference, prefersLight);
  useEffect(() => {
    applyThemeToDocument(theme);
    try { localStorage.setItem(THEME_KEY, preference); } catch { /* 存储不可用时忽略 */ }
  }, [theme, preference]);
  return { preference, setPreference, theme };
}

export default function App() {
  const [credentials, setCredentials] = useState(credentialsRead);
  const { preference: themePref, setPreference: setThemePref, theme } = useThemePreference();
  const compactNav = useMediaQuery('(max-width: 960px)');
  const [loginError, setLoginError] = useState('');
  const [busy, setBusy] = useState(false);
  const [route, setRoute] = useState(() => parseRoute(location.hash));
  const active = route.page;
  const selectedId = route.deviceId;
  const [devices, setDevices] = useState([]);
  const [alerts, setAlerts] = useState([]);
  const [events, setEvents] = useState([]);
  const [groups, setGroups] = useState([]);
  const [tags, setTags] = useState([]);
  const [details, setDetails] = useState(null);
  const [snapshotMatches, setSnapshotMatches] = useState(() => new Set());
  const [searchingSnapshots, setSearchingSnapshots] = useState(false);
  const [connection, setConnection] = useState('connecting');
  const [lastError, setLastError] = useState('');
  const [refreshing, setRefreshing] = useState(false);
  const [refreshAt, setRefreshAt] = useState(null);
  const abortRef = useRef(null);

  const handleUnauthorized = useCallback(() => {
    setCredentials('');
    try { sessionStorage.removeItem(SESSION_KEY); } catch { /* 存储不可用时忽略 */ }
  }, []);
  const api = useMemo(() => createApiClient(credentials, handleUnauthorized), [credentials, handleUnauthorized]);

  const refresh = useCallback(async (silent = false) => {
    if (!credentials) return true;
    const needs = DATA_NEEDS[active] || [];
    if (!needs.length) return true;
    if (!silent) setRefreshing(true);
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    try {
      const loaders = {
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
        const raw = Array.isArray(result.clients.clients) ? result.clients.clients : [];
        setDevices((previous) => {
          const byId = new Map(previous.map((device) => [device.client_id, device]));
          const incoming = raw.map((device) => {
            const existing = byId.get(device.client_id);
            const sourceGroups = nextGroups ?? existing?.groups ?? [];
            const sourceTags = nextTags ?? existing?.tags ?? [];
            return {
              ...device,
              groups: sourceGroups.filter((item) => (item.client_ids || []).includes(device.client_id)),
              tags: sourceTags.filter((item) => (item.client_ids || []).includes(device.client_id)),
            };
          });
          if (!previous.length) return incoming;
          const incomingById = new Map(incoming.map((device) => [device.client_id, device]));
          const stable = previous.map((device) => incomingById.get(device.client_id)).filter(Boolean);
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

  useEffect(() => {
    const sync = () => setRoute(parseRoute(location.hash));
    window.addEventListener('hashchange', sync);
    window.addEventListener('popstate', sync);
    return () => { window.removeEventListener('hashchange', sync); window.removeEventListener('popstate', sync); };
  }, []);
  const firstRoute = useRef(true);
  useEffect(() => {
    if (firstRoute.current) { firstRoute.current = false; return; }
    document.getElementById('main-content')?.focus({ preventScroll: true });
  }, [active]);
  useEffect(() => {
    if (!route.unknown) return;
    Toast.warning({ content: `页面“${route.unknown}”不存在，已返回设备中心` });
    navigate('devices', {}, true);
  }, [route.unknown]);

  const params = route.params;
  const filters = {
    query: params.q || '',
    status: params.status || 'all',
    groupFilter: params.group || 'all',
    tagFilter: params.tag || 'all',
    osFilter: params.os || 'all',
    changeFilter: params.change || 'all',
    sort: params.sort || 'recent',
  };

  useEffect(() => {
    if (!credentials || !filters.query.trim() || active !== 'devices') { setSnapshotMatches(new Set()); setSearchingSnapshots(false); return undefined; }
    let cancelled = false;
    const controller = new AbortController();
    setSearchingSnapshots(true);
    const timer = window.setTimeout(() => {
      api(`/api/search?q=${encodeURIComponent(filters.query.trim())}`, { signal: controller.signal })
        .then((result) => { if (!cancelled) setSnapshotMatches(new Set([...(result.latest_ids || []), ...(result.historical_ids || [])])); })
        .catch((error) => { if (!cancelled && !isAbortError(error)) Toast.error({ content: errorText(error) }); })
        .finally(() => { if (!cancelled) setSearchingSnapshots(false); });
    }, 250);
    return () => { cancelled = true; clearTimeout(timer); controller.abort(); };
  }, [active, api, credentials, filters.query]);

  useEffect(() => {
    if (!selectedId || !credentials) { setDetails(null); return undefined; }
    const controller = new AbortController();
    setDetails(null);
    api(`/api/clients/${encodeURIComponent(selectedId)}`, { signal: controller.signal })
      .then((result) => { if (!controller.signal.aborted) setDetails(result); })
      .catch((error) => { if (!controller.signal.aborted && !isAbortError(error)) Toast.error({ content: errorText(error) }); });
    return () => controller.abort();
  }, [api, credentials, selectedId]);

  useEffect(() => () => abortRef.current?.abort(), []);

  const onlineCount = useMemo(() => devices.filter((device) => Date.now() - new Date(device.last_seen || 0).valueOf() <= 120_000).length, [devices, refreshAt]);
  const current = devices.find((device) => device.client_id === selectedId);

  function navigate(page, options = {}, replace = false) {
    const href = routeHref(page, options);
    if (replace) history.replaceState(null, '', href); else history.pushState(null, '', href);
    setRoute(parseRoute(href));
  }
  function openDevice(id) { navigate('devices', { deviceId: id }); }
  function closeDevice() { navigate('devices'); }
  function setSelected(id) { if (id) openDevice(id); else closeDevice(); }
  function changeDetailTab(tab) { if (selectedId) navigate('devices', { deviceId: selectedId, tab }, true); }
  // 筛选条件写入 URL 查询串，可分享、可刷新保留；输入框用 replace 避免污染历史记录。
  function setFilter(key, value) {
    const paramName = { query: 'q', status: 'status', groupFilter: 'group', tagFilter: 'tag', osFilter: 'os', changeFilter: 'change', sort: 'sort' }[key] || key;
    const defaults = { q: '', status: 'all', group: 'all', tag: 'all', os: 'all', change: 'all', sort: 'recent' };
    const nextParams = { ...params, [paramName]: value === defaults[paramName] ? undefined : value };
    navigate('devices', { deviceId: selectedId, tab: route.tab, params: nextParams }, true);
  }
  function clearFilters() { navigate('devices', { deviceId: selectedId, tab: route.tab, params: {} }, true); }
  function resetAdvancedFilters() {
    const { group: _group, tag: _tag, os: _os, change: _change, ...rest } = params;
    navigate('devices', { deviceId: selectedId, tab: route.tab, params: rest }, true);
  }
  function logout() {
    abortRef.current?.abort();
    try { sessionStorage.removeItem(SESSION_KEY); } catch { /* 存储不可用时忽略 */ }
    setCredentials('');
    setDevices([]);
    setDetails(null);
    setConnection('connecting');
  }

  async function onLogin(event) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const user = String(form.get('username') || '').trim();
    const password = String(form.get('password') || '');
    if (!user || !password) { setLoginError('请输入用户名和密码'); return; }
    setBusy(true);
    setLoginError('');
    const next = encodeCredentials(user, password);
    try {
      const response = await fetch('/api/clients', { headers: { Authorization: `Basic ${next}` }, cache: 'no-store' });
      if (!response.ok) throw new Error(response.status === 401 ? '用户名或密码错误' : `无法读取设备列表（HTTP ${response.status}）`);
      const data = await response.json();
      try { sessionStorage.setItem(SESSION_KEY, next); } catch { /* 存储不可用时忽略 */ }
      setDevices(Array.isArray(data.clients) ? data.clients.map((device) => ({ ...device, groups: [], tags: [] })) : []);
      setCredentials(next);
    } catch (error) { setLoginError(errorText(error)); }
    finally { setBusy(false); }
  }

  if (!credentials) return <LoginPage onSubmit={onLogin} error={loginError} busy={busy} />;

  const menu = [
    { key: 'devices', label: '设备', icon: <IconDesktop /> },
    { key: 'alerts', label: <span className="nav-label">告警{alerts.length > 0 && <Badge className="nav-badge" count={alerts.length} />}</span>, icon: <IconBell /> },
    { key: 'operations', label: '运维', icon: <IconCommand /> },
    { key: 'agents', label: '节点', icon: <IconCloud /> },
    { key: 'identity', label: '身份', icon: <IconIdentity /> },
  ];
  const pageLabels = { devices: '设备', alerts: '告警', operations: '运维', agents: '节点', identity: '身份' };
  const themeConfig = { ...buildAntdTheme(theme), algorithm: theme === 'light' ? antdTheme.defaultAlgorithm : antdTheme.darkAlgorithm };
  const mobileMenu = {
    items: [
      { key: 'theme', label: '界面主题', children: THEME_OPTIONS.map((option) => ({ key: `theme:${option.value}`, label: `${option.label}${themePref === option.value ? ' ✓' : ''}` })) },
      { key: 'refresh', label: '立即刷新' },
      { type: 'divider' },
      { key: 'logout', label: '退出登录', danger: true },
    ],
    onClick: ({ key }) => {
      if (key === 'refresh') void refresh();
      else if (key === 'logout') logout();
      else if (key.startsWith('theme:')) setThemePref(key.slice(6));
    },
  };
  const connectionLabel = connection === 'ok' ? '服务已连接' : connection === 'error' ? '连接异常' : '连接中';

  return (
    <ConfigProvider theme={themeConfig} getPopupContainer={(trigger) => trigger?.parentElement || document.body}>
      <AntdApp>
        <ToastBridge />
        <a className="skip-link" href="#main-content">跳到主要内容</a>
        <span className="sr-only" role="status" aria-live="polite">{alerts.length ? `当前有 ${alerts.length} 条待处理告警` : ''}</span>
        <Layout className={`shell${compactNav ? ' nav-collapsed' : ''}`}>
        <Sider className="sider" aria-label="侧边导航" collapsed={compactNav} collapsedWidth={64} width={224} trigger={null}>
          <div className="brand"><div className="brand-icon" aria-hidden="true"><IconActivity size="large" /></div><div><b>Furnace</b><span>桌面运维中心</span></div></div>
          <div className="sider-caption">控制台</div>
          <Menu className="main-nav" mode="inline" selectedKeys={[active]} items={menu} onClick={({ key }) => navigate(key)} />
          <div className="sider-bottom"><Text type="secondary">Furnace EE · 服务器</Text></div>
        </Sider>
        <Layout className="main-layout">
          <Header className="topbar">
            <div className="crumb">桌面运维 <span aria-hidden="true">/</span> {pageLabels[active] || '设备'}</div>
            <div className="topbar-actions">
              <Tag
                className={`connection-tag${connection === 'error' ? ' is-error' : ''}`}
                color={connection === 'ok' ? 'green' : connection === 'error' ? 'red' : 'default'}
                prefixIcon={<i className={`online-dot${connection === 'ok' ? ' online' : ''}`} aria-hidden="true" />}
                title={connection === 'error' ? lastError : undefined}
                role="status"
                aria-live="polite"
              >{connectionLabel}</Tag>
              {connection === 'error' && <Button size="small" onClick={() => void refresh()} loading={refreshing}>重试</Button>}
              <span className="topbar-meta"><Text type="secondary">{refreshAt ? `更新于 ${refreshAt.toLocaleString('zh-CN', { dateStyle: 'medium', timeStyle: 'short' })}` : '读取状态中'}</Text></span>
              <div className="topbar-desktop">
                <Select size="small" value={themePref} onChange={setThemePref} aria-label="界面主题" options={THEME_OPTIONS} />
                <Button icon={<IconRefresh />} type="text" onClick={() => void refresh()} loading={refreshing}>刷新</Button>
                <Button type="text" onClick={logout}>退出</Button>
              </div>
              <Dropdown menu={mobileMenu} trigger={['click']} placement="bottomRight">
                <Button className="topbar-mobile" type="text" icon={<IconMore />} aria-label="更多操作">更多</Button>
              </Dropdown>
            </div>
          </Header>
          <Content id="main-content" tabIndex={-1} className="page-content">
            <AppErrorBoundary key={active}>
              <Suspense fallback={<PageSkeleton />}>
                {active === 'devices' && (
                  <DevicesPage
                    api={api} onRefresh={refresh} devices={devices} total={devices.length} online={onlineCount} alerts={alerts.length}
                    groups={groups} tags={tags} filters={filters} onFilterChange={setFilter} onClearFilters={clearFilters} onResetAdvanced={resetAdvancedFilters}
                    searching={searchingSnapshots} selected={selectedId} setSelected={setSelected} current={current} details={details}
                    detailTab={route.tab} onDetailTabChange={changeDetailTab} snapshotMatches={snapshotMatches}
                  />
                )}
                {active === 'alerts' && <MonitoringPage api={api} onRefresh={refresh} onOpenDevice={openDevice} alerts={alerts} events={events} />}
                {active === 'operations' && <OperationsPage api={api} devices={devices} />}
                {active === 'agents' && <AgentsPage api={api} />}
                {active === 'identity' && <IdentityPage api={api} devices={devices} refresh={refresh} />}
              </Suspense>
            </AppErrorBoundary>
          </Content>
        </Layout>
      </Layout>
      </AntdApp>
    </ConfigProvider>
  );
}
