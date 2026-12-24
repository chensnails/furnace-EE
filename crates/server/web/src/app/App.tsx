import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { App as AntdApp, Badge, Button, ConfigProvider, Drawer, Dropdown, Layout, Menu, Select, Tag, Tooltip, Typography, theme as antdTheme } from 'antd';
import {
  BellOutlined as IconBell, CloudOutlined as IconCloud, DeploymentUnitOutlined as IconCommand,
  DesktopOutlined as IconDesktop, SolutionOutlined as IconIdentity, MenuFoldOutlined, MenuOutlined, MenuUnfoldOutlined, MoreOutlined as IconMore,
  ReloadOutlined as IconRefresh, ApiOutlined as IconApi, DatabaseOutlined as IconAssets,
  ClusterOutlined as IconNetwork, AppstoreOutlined as IconOverview, ApartmentOutlined as IconNms,
  WarningOutlined as IconWarning,
} from '@ant-design/icons';
import AppErrorBoundary from './AppErrorBoundary';
import { ErrorState, PageSkeleton } from '../components/StateViews';
import GlobalSearch from '../components/GlobalSearch';
import { bindToast, Toast } from '../lib/toast';
import { buildAntdTheme, THEME_OPTIONS } from '../theme/tokens';
import { createApiClient, credentialsRead, encodeCredentials, errorText, isAbortError, SESSION_KEY } from '../lib/api';
import { useMediaQuery } from '../hooks/useMediaQuery';
import { useHashRoute } from '../hooks/useHashRoute';
import { useServerData } from '../hooks/useServerData';
import { useThemePreference } from '../hooks/useThemePreference';
import LoginPage from '../pages/LoginPage';

const { Header, Sider, Content } = Layout;
const { Text } = Typography;
const NAV_WIDTH_KEY = 'furnace.nav-width';
const NAV_COLLAPSED_KEY = 'furnace.nav-collapsed';
const NAV_MIN_WIDTH = 184;
const NAV_MAX_WIDTH = 320;

/** 品牌炉芯图标：与 Ant Outlined 同为 1.7px 线性描边，保证图标语言统一。 */
function BrandGlyph() {
  return (
    <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M12 3.2c2.6 2.1 4.4 4.8 4.4 7.7a4.4 4.4 0 0 1-8.8 0c0-1.3.4-2.6 1.2-3.8.2 1.5 1 2.4 2 2.6-.2-2.5.6-4.7 1.2-6.5Z" />
      <path d="M7.2 17.6h9.6" />
      <path d="M5.2 20.6h13.6" />
    </svg>
  );
}

const SubsystemsPage = lazy(() => import('../pages/SubsystemsPage'));
const NmsPage = lazy(() => import('../pages/NmsPage'));
const DevicesPage = lazy(() => import('../pages/DevicesPage'));
const MonitoringPage = lazy(() => import('../pages/MonitoringPage'));
const OperationsPage = lazy(() => import('../pages/OperationsPage'));
const AgentsPage = lazy(() => import('../pages/AgentsPage'));
const IdentityPage = lazy(() => import('../pages/IdentityPage'));
const ApiPage = lazy(() => import('../pages/ApiPage'));
const AssetsPage = lazy(() => import('../pages/AssetsPage'));
const IpamPage = lazy(() => import('../pages/IpamPage'));
const LinkagePage = lazy(() => import('../pages/LinkagePage'));
const DeviceDetail = lazy(() => import('../pages/DeviceDetail'));

// 把 antd App 上下文里的 message 实例注入 Toast 模块，确保提示跟随当前主题。
function ToastBridge() {
  const { message } = AntdApp.useApp();
  useEffect(() => {
    bindToast({
      success: (content) => { void message.success(content); },
      error: (content) => { void message.error(content); },
      warning: (content) => { void message.warning(content); },
      info: (content) => { void message.info(content); },
    });
  }, [message]);
  return null;
}

export default function App() {
  const [credentials, setCredentials] = useState(credentialsRead);
  const { preference: themePref, setPreference: setThemePref, theme } = useThemePreference();
  const mobileNav = useMediaQuery('(max-width: 768px)');
  const [navCollapsed, setNavCollapsed] = useState(() => {
    try { return localStorage.getItem(NAV_COLLAPSED_KEY) !== 'false'; } catch { return true; }
  });
  const [mobileMenuOpen, setMobileMenuOpen] = useState(false);
  const [navWidth, setNavWidth] = useState(() => {
    try {
      const stored = localStorage.getItem(NAV_WIDTH_KEY);
      const saved = Number(stored);
      return stored !== null && Number.isFinite(saved) ? Math.min(NAV_MAX_WIDTH, Math.max(NAV_MIN_WIDTH, saved)) : 224;
    } catch { return 224; }
  });
  const [loginError, setLoginError] = useState('');
  const [busy, setBusy] = useState(false);
  const { route, navigate } = useHashRoute();
  const active = route.page;
  // 设备详情 id 仅对桌面运维系统生效；网络管理设备详情走 NMS 自己的接口，避免误请求 /api/clients。
  const selectedId = active === 'devices' ? route.deviceId : '';

  const handleUnauthorized = useCallback(() => {
    setCredentials('');
    try { sessionStorage.removeItem(SESSION_KEY); } catch { /* 存储不可用时忽略 */ }
  }, []);
  const api = useMemo(() => createApiClient(credentials, handleUnauthorized), [credentials, handleUnauthorized]);
  const {
    devices, setDevices, alerts, events, groups, tags, details, setDetails,
    snapshotMatches, setSnapshotMatches, searchingSnapshots, setSearchingSnapshots,
    connection, lastError, refreshing, refreshAt, refresh, reset,
  } = useServerData({ api, active, credentials, selectedId });

  const firstRoute = useRef(true);
  useEffect(() => {
    if (firstRoute.current) { firstRoute.current = false; return; }
    document.getElementById('main-content')?.focus({ preventScroll: true });
  }, [active]);
  useEffect(() => {
    if (!route.unknown) return;
    Toast.warning({ content: `页面“${route.unknown}”不存在，已返回设备中心` });
    navigate('devices', {}, true);
  }, [route.unknown, navigate]);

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
  }, [active, api, credentials, filters.query, setSearchingSnapshots, setSnapshotMatches]);

  // 在线判定以最近一次刷新时间为基准，refreshAt 变化时重新计算。
  const nowMs = refreshAt ? new Date(refreshAt).getTime() : Date.now();
  const onlineCount = useMemo(() => devices.filter((device) => nowMs - new Date(device.last_seen || 0).valueOf() <= 120_000).length, [devices, nowMs]);
  const current = devices.find((device) => device.client_id === selectedId);

  function openDevice(id) { navigate('devices', { deviceId: id, params: active === 'devices' ? route.params : undefined }); }
  function openAccess(address) { navigate('nms', { params: { tab: 'access', q: address } }); }
  function closeDevice() {
    const { tab: _tab, ...listParams } = route.params;
    navigate('devices', { params: listParams }, true);
  }
  function setSelected(id) { if (id) openDevice(id); else closeDevice(); }
  function changeDetailTab(tab) { if (selectedId) navigate('devices', { deviceId: selectedId, tab, params: route.params }, true); }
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
    try { sessionStorage.removeItem(SESSION_KEY); } catch { /* 存储不可用时忽略 */ }
    setCredentials('');
    reset();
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

  const themeConfig = { ...buildAntdTheme(theme), algorithm: theme === 'light' ? antdTheme.defaultAlgorithm : antdTheme.darkAlgorithm };
  if (!credentials) {
    return (
      <ConfigProvider theme={themeConfig} getPopupContainer={(trigger) => trigger?.parentElement || document.body}>
        <AntdApp>
          <LoginPage onSubmit={onLogin} error={loginError} busy={busy} />
        </AntdApp>
      </ConfigProvider>
    );
  }

  const pendingAlertCount = alerts.filter((item) => item.status !== 'acknowledged').length;
  // 四大子系统分组：桌面运维、资产、IP 管理、网络管理。
  const navItems: any = [
    { key: 'subsystems', label: '子系统总览', icon: <IconOverview /> },
    { key: 'linkage', label: '联动异常', title: '资产与地址联动异常', icon: <IconWarning /> },
    {
      type: 'group',
      key: 'group-desktop',
      label: '桌面运维系统',
      children: [
        { key: 'devices', label: '设备', icon: <IconDesktop /> },
        { key: 'alerts', label: <span className="nav-label">告警{pendingAlertCount > 0 && <Badge className="nav-badge" count={pendingAlertCount} />}</span>, title: '告警', icon: <IconBell /> },
        { key: 'operations', label: '运维', icon: <IconCommand /> },
        { key: 'agents', label: '节点', icon: <IconCloud /> },
        { key: 'identity', label: '身份', icon: <IconIdentity /> },
        { key: 'api', label: '接口', icon: <IconApi /> },
      ],
    },
    {
      type: 'group',
      key: 'group-assets',
      label: '资产系统',
      children: [{ key: 'assets', label: '资产台账', title: '资产系统', icon: <IconAssets /> }],
    },
    {
      type: 'group',
      key: 'group-ipam',
      label: 'IP 管理系统',
      children: [{ key: 'ipam', label: 'IP 管理', icon: <IconNetwork /> }],
    },
    {
      type: 'group',
      key: 'group-nms',
      label: '网络管理系统',
      children: [{ key: 'nms', label: '网络管理', title: '网络管理系统', icon: <IconNms /> }],
    },
  ];
  const pageLabels: Record<string, string> = { subsystems: '子系统总览', linkage: '联动异常', devices: '设备', alerts: '告警', operations: '运维', agents: '节点', identity: '身份', assets: '资产系统', ipam: 'IP 管理', api: '接口', nms: '网络管理系统' };
  const subsystemLabels: Record<string, string> = {
    subsystems: '系统总览', linkage: '联动中心', devices: '桌面运维系统', alerts: '桌面运维系统', operations: '桌面运维系统', agents: '桌面运维系统', identity: '桌面运维系统', api: '桌面运维系统',
    assets: '资产系统', ipam: 'IP 管理系统', nms: '网络管理系统',
  };
  const mobileMenu: any = {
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

  function resizeNav(event) {
    if (mobileNav || navCollapsed) return;
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = navWidth;
    let currentWidth = startWidth;
    const move = (moveEvent) => {
      const next = Math.min(NAV_MAX_WIDTH, Math.max(NAV_MIN_WIDTH, startWidth + moveEvent.clientX - startX));
      currentWidth = next;
      setNavWidth(next);
    };
    const stop = () => {
      document.body.style.cursor = '';
      document.body.style.userSelect = '';
      try { localStorage.setItem(NAV_WIDTH_KEY, String(currentWidth)); } catch { /* 存储不可用时忽略 */ }
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', stop);
    };
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', stop, { once: true });
  }
  function toggleNav() {
    setNavCollapsed((collapsed) => {
      const next = !collapsed;
      try { localStorage.setItem(NAV_COLLAPSED_KEY, String(next)); } catch { /* 存储不可用时忽略 */ }
      return next;
    });
  }
  async function navigateFromMenu(key: string) {
    navigate(key as any);
    setMobileMenuOpen(false);
  }
  const navigationMenu = <Menu className="main-nav" mode="inline" selectedKeys={[active]} items={navItems} onClick={({ key }) => void navigateFromMenu(key)} />;
  const brand = (mobile = false) => <div className={`brand${mobile ? ' brand-mobile' : ''}`}>
    <Tooltip title="Furnace 桌面运维中心" placement="right"><div className="brand-icon" aria-label="Furnace" role="img"><BrandGlyph /></div></Tooltip>
    <div className="brand-copy"><b>Furnace</b><span>桌面运维中心</span></div>
    {!mobile && <Tooltip title={navCollapsed ? '展开导航' : '收起导航'} placement="right"><Button className="nav-toggle" type="text" size="small" aria-label={navCollapsed ? '展开导航栏' : '收起导航栏'} onClick={toggleNav} icon={navCollapsed ? <MenuUnfoldOutlined /> : <MenuFoldOutlined />} /></Tooltip>}
  </div>;

  return (
    <ConfigProvider theme={themeConfig} getPopupContainer={(trigger) => trigger?.parentElement || document.body}>
      <AntdApp>
        <ToastBridge />
        <a className="skip-link" href="#main-content">跳到主要内容</a>
        <span className="sr-only" role="status" aria-live="polite">{alerts.filter((item) => item.status !== 'acknowledged').length ? `当前有 ${alerts.filter((item) => item.status !== 'acknowledged').length} 条待处理告警` : ''}</span>
        <Layout className={`shell${!mobileNav && navCollapsed ? ' nav-collapsed' : ''}`}>
        {!mobileNav && <Sider className="sider" aria-label="侧边导航" collapsed={navCollapsed} collapsedWidth={80} width={navWidth} style={{ width: navCollapsed ? 80 : navWidth }} trigger={null}>
          {brand()}
          <div className="sider-caption">控制台</div>
          {navigationMenu}
          <div className="sider-bottom"><Text type="secondary">Furnace EE · 服务器</Text></div>
          {!navCollapsed && <div className="sider-resize" role="separator" tabIndex={0} aria-label="调整导航栏宽度" aria-orientation="vertical" aria-valuemin={NAV_MIN_WIDTH} aria-valuemax={NAV_MAX_WIDTH} aria-valuenow={navWidth} onPointerDown={resizeNav} onKeyDown={(event) => {
            if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
            event.preventDefault();
            const next = Math.min(NAV_MAX_WIDTH, Math.max(NAV_MIN_WIDTH, navWidth + (event.key === 'ArrowRight' ? 10 : -10)));
            setNavWidth(next);
            try { localStorage.setItem(NAV_WIDTH_KEY, String(next)); } catch { /* 存储不可用时忽略 */ }
          }} />}
        </Sider>}
        <Layout className={`main-layout${mobileNav ? ' mobile-layout' : ''}`} style={{ marginLeft: mobileNav ? 0 : navCollapsed ? 80 : navWidth }}>
          <Header className="topbar">
            <div className="topbar-leading">
              {mobileNav && <Button className="mobile-nav-trigger" type="text" icon={<MenuOutlined />} aria-label="打开导航菜单" onClick={() => setMobileMenuOpen(true)} />}
              <div className="crumb">{subsystemLabels[active] || '桌面运维系统'} <span aria-hidden="true">/</span> {pageLabels[active] || '设备'}</div>
            </div>
            <div className="topbar-actions">
              <div className="topbar-search">
                <GlobalSearch
                  api={api}
                  onOpenDevice={(id) => navigate('devices', { deviceId: id })}
                  onOpenAsset={(id) => navigate('assets', { params: { tab: 'query', asset_id: id } })}
                  onOpenAddress={(address) => navigate('ipam', { params: { tab: 'addresses', search: address } })}
                />
              </div>
              <Tag
                className={`connection-tag${connection === 'error' ? ' is-error' : ''}`}
                color={connection === 'ok' ? 'green' : connection === 'error' ? 'red' : 'default'}
                title={connection === 'error' ? lastError : undefined}
                role="status"
                aria-live="polite"
              ><i className={`online-dot${connection === 'ok' ? ' online' : ''}`} aria-hidden="true" /> {connectionLabel}</Tag>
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
                {active === 'subsystems' && <SubsystemsPage api={api} onNavigate={(page: any) => navigate(page)} />}
                {active === 'linkage' && <LinkagePage api={api} />}
                {active === 'devices' && !selectedId && (
                  <DevicesPage
                    api={api} onRefresh={refresh} devices={devices} total={devices.length} online={onlineCount} alerts={alerts.filter((item) => item.status !== 'acknowledged').length}
                    groups={groups} tags={tags} filters={filters} onFilterChange={setFilter} onClearFilters={clearFilters} onResetAdvanced={resetAdvancedFilters}
                    searching={searchingSnapshots} selected="" setSelected={setSelected}
                    snapshotMatches={snapshotMatches} onOpenAssets={() => navigate('assets')} onOpenAlerts={() => navigate('alerts')}
                  />
                )}
                {active === 'devices' && selectedId && current && <DeviceDetail key={selectedId} api={api} onRefresh={refresh} onReloadDetails={async () => { try { setDetails(await api(`/api/clients/${encodeURIComponent(selectedId)}`)); } catch { /* 保留当前详情，下次轮询或手动刷新会重试 */ } }} onDeleted={closeDevice} current={current} details={details} tab={route.tab || 'overview'} onTabChange={changeDetailTab} onOpenAssets={(clientId: string) => navigate('assets', { params: { client_id: clientId } })} onBack={closeDevice} />}
                {active === 'devices' && selectedId && !current && (refreshAt ? <ErrorState title="未找到设备" message="该设备可能已删除，或当前账号无权查看。" onRetry={() => { void refresh(); }} /> : <PageSkeleton />)}
                {active === 'alerts' && <MonitoringPage api={api} onRefresh={refresh} onOpenDevice={openDevice} alerts={alerts} events={events} />}
                {active === 'operations' && <OperationsPage api={api} devices={devices} />}
                {active === 'agents' && <AgentsPage api={api} />}
                {active === 'identity' && <IdentityPage api={api} devices={devices} refresh={refresh} />}
                {active === 'assets' && <AssetsPage api={api} devices={devices} onOpenDevice={openDevice} params={route.params} />}
                {active === 'ipam' && <IpamPage api={api} devices={devices} onOpenDevice={openDevice} onOpenAccess={openAccess} params={route.params} />}
                {active === 'api' && <ApiPage api={api} />}
                {active === 'nms' && <NmsPage api={api} params={route.params} deviceId={route.deviceId} tab={route.tab} onNavigate={navigate} />}
              </Suspense>
            </AppErrorBoundary>
          </Content>
        </Layout>
        {mobileNav && <Drawer className="mobile-nav-drawer" placement="left" width="min(84vw, 300px)" open={mobileMenuOpen} onClose={() => setMobileMenuOpen(false)} title={brand(true)}>{navigationMenu}<div className="sider-bottom"><Text type="secondary">Furnace EE · 服务器</Text></div></Drawer>}
      </Layout>
      </AntdApp>
    </ConfigProvider>
  );
}
