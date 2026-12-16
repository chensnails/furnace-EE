import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { createRoot } from 'react-dom/client';
import {
  Badge, Button, ButtonGroup, Card, Checkbox, Collapse, ConfigProvider, Descriptions, Empty, Input,
  AntTheme, Layout, Modal, Nav, RadioGroup, Select, SideSheet, Space, Spin, Switch, Table, Tabs, Tag, Toast, Typography,
} from './antd-adapter';
import {
  RadarChartOutlined as IconActivity, WarningOutlined as IconAlertTriangle, BellOutlined as IconBell,
  CloudOutlined as IconCloud, DeploymentUnitOutlined as IconCommand, DesktopOutlined as IconDesktop,
  HistoryOutlined as IconHistory, IdcardOutlined as IconIdentity, ReloadOutlined as IconRefresh,
  SearchOutlined as IconSearch, StarFilled as IconStar, StarOutlined as IconStarStroked,
} from '@ant-design/icons';
import 'antd/dist/reset.css';
import './style.css';

const { Header, Sider, Content } = Layout;
const { Title, Text } = Typography;
const SESSION_KEY = 'furnace-server.credentials';
const ONLINE_MS = 120_000;
const PAGE_SIZE_OPTIONS = [10, 20, 50, 100];
const THEME_KEY = 'furnace-ui.theme';
const FAVORITES_KEY = 'furnace-ui.favorites';
const tablePagination = (pageSize = 10) => ({ pageSize, showTotal: true, showSizeChanger: true, pageSizeOpts: PAGE_SIZE_OPTIONS, showQuickJumper: false });

function credentialsRead() { try { return sessionStorage.getItem(SESSION_KEY) || ''; } catch { return ''; } }
function encodeCredentials(user, password) {
  return btoa(Array.from(new TextEncoder().encode(`${user}:${password}`), (byte) => String.fromCharCode(byte)).join(''));
}
function humanTime(value) {
  if (!value) return '—';
  const date = new Date(value);
  return Number.isNaN(date.valueOf()) ? value : new Intl.DateTimeFormat('zh-CN', { dateStyle: 'medium', timeStyle: 'short' }).format(date);
}
function isOnline(device) { return Date.now() - new Date(device.last_seen).valueOf() <= ONLINE_MS; }
function errorText(error) { return error instanceof Error ? error.message : '请求失败'; }
// 破坏性操作的确认框统一使用 danger 按钮,降低误操作风险。
function confirmDanger(options) {
  return Modal.confirm({ ...options, okButtonProps: { ...(options.okButtonProps || {}), type: 'danger', theme: 'solid' } });
}

class AppErrorBoundary extends React.Component {
  constructor(props) { super(props); this.state = { error: null }; }
  static getDerivedStateFromError(error) { return { error }; }
  componentDidCatch(error) { console.error('Furnace UI render error', error); }
  render() {
    if (!this.state.error) return this.props.children;
    return <main className="fatal-error"><Card bordered><Title heading={3}>页面加载失败</Title><Text type="tertiary">{errorText(this.state.error)}</Text><Space><Button theme="solid" type="primary" onClick={() => location.reload()}>重新加载</Button><Button onClick={() => { sessionStorage.removeItem(SESSION_KEY); location.reload(); }}>重新登录</Button></Space></Card></main>;
  }
}

function App() {
  const [credentials, setCredentials] = useState(credentialsRead);
  const [theme, setTheme] = useState(() => { try { return localStorage.getItem(THEME_KEY) || localStorage.getItem('furnace-semi.theme') || 'glass'; } catch { return 'glass'; } });
  const [loginError, setLoginError] = useState('');
  const [busy, setBusy] = useState(false);
  const [active, setActive] = useState((location.hash.slice(1) || 'devices') === 'events' ? 'alerts' : location.hash.slice(1) || 'devices');
  const [devices, setDevices] = useState([]);
  const [alerts, setAlerts] = useState([]);
  const [events, setEvents] = useState([]);
  const [groups, setGroups] = useState([]);
  const [tags, setTags] = useState([]);
  const [selectedId, setSelectedId] = useState('');
  const [details, setDetails] = useState(null);
  const [query, setQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState('all');
  const [groupFilter, setGroupFilter] = useState('all');
  const [tagFilter, setTagFilter] = useState('all');
  const [snapshotMatches, setSnapshotMatches] = useState(new Set());
  const [searchingSnapshots, setSearchingSnapshots] = useState(false);
  const [loading, setLoading] = useState(false);
  const [refreshAt, setRefreshAt] = useState(null);

  const api = useCallback(async (path, options = {}) => {
    const response = await fetch(path, {
      ...options,
      cache: 'no-store',
      headers: { Authorization: `Basic ${credentials}`, ...(options.headers || {}) },
    });
    if (response.status === 401) {
      setCredentials('');
      sessionStorage.removeItem(SESSION_KEY);
      throw new Error('登录已失效，请重新登录');
    }
    const data = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(data.error || `请求失败（HTTP ${response.status}）`);
    return data;
  }, [credentials]);

  const refresh = useCallback(async (silent = false) => {
    if (!credentials) return;
    setLoading(true);
    try {
      const [clientData, alertData, eventData, groupData, tagData] = await Promise.all([
        api('/api/clients'), api('/api/alerts'), api('/api/events'), api('/api/admin/groups'), api('/api/admin/tags'),
      ]);
      const nextGroups = Array.isArray(groupData.groups) ? groupData.groups : [];
      const nextTags = Array.isArray(tagData.tags) ? tagData.tags : [];
      setGroups(nextGroups); setTags(nextTags);
      const incoming = (Array.isArray(clientData.clients) ? clientData.clients : []).map((device) => ({
        ...device,
        groups: nextGroups.filter((item) => (item.client_ids || []).includes(device.client_id)),
        tags: nextTags.filter((item) => (item.client_ids || []).includes(device.client_id)),
      }));
      setDevices((previous) => {
        if (!previous.length) return incoming;
        const byId = new Map(incoming.map((device) => [device.client_id, device]));
        const stable = previous.map((device) => byId.get(device.client_id)).filter(Boolean);
        const known = new Set(previous.map((device) => device.client_id));
        return [...stable, ...incoming.filter((device) => !known.has(device.client_id))];
      });
      setAlerts(Array.isArray(alertData.alerts) ? alertData.alerts : []);
      setEvents(Array.isArray(eventData.events) ? eventData.events : []);
      setRefreshAt(new Date());
    } catch (error) {
      // 轮询失败保持静默，避免网络抖动时每 30 秒弹一次提示；手动刷新仍会提示。
      if (!silent) Toast.error({ content: errorText(error) });
    } finally { setLoading(false); }
  }, [api, credentials]);

  useEffect(() => { if (credentials) void refresh(); }, [credentials, refresh]);
  useEffect(() => { document.body.setAttribute('theme-mode', theme); try { localStorage.setItem(THEME_KEY, theme); } catch {} }, [theme]);
  useEffect(() => {
    if (!credentials || !query.trim()) { setSnapshotMatches(new Set()); setSearchingSnapshots(false); return undefined; }
    let cancelled = false;
    setSearchingSnapshots(true);
    const timer = window.setTimeout(() => {
      api(`/api/search?q=${encodeURIComponent(query.trim())}`)
        .then((result) => { if (!cancelled) setSnapshotMatches(new Set([...(result.latest_ids || []), ...(result.historical_ids || [])])); })
        .catch((error) => { if (!cancelled) Toast.error({ content: errorText(error) }); })
        .finally(() => { if (!cancelled) setSearchingSnapshots(false); });
    }, 250);
    return () => { cancelled = true; clearTimeout(timer); };
  }, [api, credentials, query]);
  useEffect(() => {
    if (!credentials) return undefined;
    const timer = window.setInterval(() => void refresh(true), 30_000);
    return () => window.clearInterval(timer);
  }, [credentials, refresh]);
  useEffect(() => {
    // 浏览器前进/后退时在控制台内切换页面，而不是直接退出应用。
    const sync = () => { const page = location.hash.slice(1) || 'devices'; setActive(page === 'events' ? 'alerts' : page); setSelectedId(''); };
    window.addEventListener('hashchange', sync);
    return () => window.removeEventListener('hashchange', sync);
  }, []);
  useEffect(() => {
    if (!selectedId || !credentials) { setDetails(null); return undefined; }
    let cancelled = false;
    setDetails(null);
    api(`/api/clients/${encodeURIComponent(selectedId)}`)
      .then((result) => { if (!cancelled) setDetails(result); })
      .catch((error) => { if (!cancelled) Toast.error({ content: errorText(error) }); });
    return () => { cancelled = true; };
  }, [api, credentials, selectedId]);

  const filteredDevices = useMemo(() => devices.filter((device) => {
    const text = `${device.note} ${device.hostname} ${device.manufacturer} ${device.model} ${device.client_id} ${device.os_name} ${device.ip_addresses?.join(' ')} ${device.mac_addresses?.join(' ')}`.toLowerCase();
    if (query && !text.includes(query.toLowerCase()) && !snapshotMatches.has(device.client_id)) return false;
    if (groupFilter !== 'all' && !device.groups?.some((group) => String(group.id) === groupFilter)) return false;
    if (tagFilter !== 'all' && !device.tags?.some((tag) => String(tag.id) === tagFilter)) return false;
    return statusFilter === 'all' || (statusFilter === 'online' ? isOnline(device) : !isOnline(device));
  }), [devices, query, statusFilter, snapshotMatches, groupFilter, tagFilter]);
  const onlineCount = devices.filter(isOnline).length;
  const current = devices.find((device) => device.client_id === selectedId);

  function navigate(page) { setActive(page); setSelectedId(''); history.pushState(null, '', `#${page}`); }
  function openDevice(id) { setActive('devices'); setSelectedId(id); history.replaceState(null, '', '#devices'); }
  function logout() { sessionStorage.removeItem(SESSION_KEY); setCredentials(''); setDevices([]); setSelectedId(''); }

  async function onLogin(event) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const user = String(form.get('username') || '').trim();
    const password = String(form.get('password') || '');
    if (!user || !password) { setLoginError('请输入用户名和密码'); return; }
    setBusy(true); setLoginError('');
    const next = encodeCredentials(user, password);
    try {
      const response = await fetch('/api/clients', { headers: { Authorization: `Basic ${next}` }, cache: 'no-store' });
      if (!response.ok) throw new Error(response.status === 401 ? '用户名或密码错误' : `无法读取设备列表（HTTP ${response.status}）`);
      const data = await response.json();
      sessionStorage.setItem(SESSION_KEY, next);
      setDevices(data.clients || []);
      setCredentials(next);
    } catch (error) { setLoginError(errorText(error)); }
    finally { setBusy(false); }
  }

  if (!credentials) return <Login onSubmit={onLogin} error={loginError} busy={busy} />;

  const menu = [
    { itemKey: 'devices', label: '设备', text: '设备', icon: <IconDesktop /> },
    { itemKey: 'alerts', label: '告警', text: <span className="nav-label">告警{alerts.length > 0 && <Badge className="nav-badge" count={alerts.length} />}</span>, icon: <IconBell /> },
    { itemKey: 'operations', label: '运维', text: '运维', icon: <IconCommand /> },
    { itemKey: 'agents', label: '节点', text: '节点', icon: <IconCloud /> },
    { itemKey: 'identity', label: '身份', text: '身份', icon: <IconIdentity /> },
  ];

  const darkTheme = theme !== 'light';
  const palette = theme === 'warm'
    ? { primary: '#d8965b', success: '#5cbf8a', warning: '#e7b15d', background: '#1f1b18', container: '#29231e', elevated: '#312a24', text: '#f6eee7', border: '#4a3f35' }
    : theme === 'light'
      ? { primary: '#1677ff', success: '#1f9d70', warning: '#d48806', background: '#f5f7fa', container: '#ffffff', elevated: '#ffffff', text: '#1f2329', border: '#d9dfe7' }
      : { primary: '#5d9eea', success: '#54c899', warning: '#e9a657', background: '#141820', container: '#1d2430', elevated: '#252f3d', text: '#f2f5f9', border: '#344152' };
  return <ConfigProvider
    theme={{
      cssVar: true,
      algorithm: darkTheme ? AntTheme.darkAlgorithm : AntTheme.defaultAlgorithm,
      token: {
        colorPrimary: palette.primary, colorSuccess: palette.success, colorWarning: palette.warning,
        colorBgBase: palette.background, colorBgContainer: palette.container, colorBgElevated: palette.elevated,
        colorText: palette.text, colorBorder: palette.border, borderRadius: 8,
        fontFamily: 'Inter,-apple-system,BlinkMacSystemFont,"Segoe UI","Microsoft YaHei",sans-serif',
      },
      components: {
        Layout: { headerBg: palette.container, siderBg: palette.container, bodyBg: palette.background },
        Card: { headerBg: 'transparent' },
        Table: { headerBg: palette.elevated },
      },
    }}
    getPopupContainer={(trigger) => trigger?.parentElement || document.body}
  >
    <Layout className="shell">
      <Sider className="sider" style={{ width: 224, minWidth: 224, maxWidth: 224 }}>
        <div className="brand"><div className="brand-icon"><IconActivity size="large" /></div><div><b>Furnace</b><span>桌面运维中心</span></div></div>
        <div className="sider-caption">控制台</div>
        <Nav className="main-nav" selectedKeys={[active]} items={menu} onSelect={({ itemKey }) => navigate(itemKey)} />
        <div className="sider-bottom"><Text type="tertiary">Furnace EE · 服务器</Text></div>
      </Sider>
      <Layout className="main-layout">
        <Header className="topbar">
          <div className="crumb">桌面运维 <span>/</span> {menu.find((item) => item.itemKey === active)?.label || '设备'}</div>
          <Space>
            <Tag color="green" prefixIcon={<i className="online-dot" />}>服务已连接</Tag>
            <Text type="tertiary" size="small">{refreshAt ? `更新于 ${humanTime(refreshAt)}` : '读取状态中'}</Text>
            <Select size="small" value={theme} onChange={setTheme} aria-label="界面主题" optionList={[{value:'dark',label:'深色'},{value:'warm',label:'暖灰'},{value:'glass',label:'玻璃'},{value:'light',label:'浅色'}]} />
            <Button icon={<IconRefresh />} theme="borderless" onClick={() => void refresh()} loading={loading}>刷新</Button>
            <Button theme="borderless" onClick={logout}>退出</Button>
          </Space>
        </Header>
        <Content className="page-content">
          {active === 'devices' && <DevicesPage api={api} onRefresh={refresh} devices={filteredDevices} total={devices.length} online={onlineCount} alerts={alerts.length} groups={groups} tags={tags} groupFilter={groupFilter} setGroupFilter={setGroupFilter} tagFilter={tagFilter} setTagFilter={setTagFilter} query={query} setQuery={setQuery} searching={searchingSnapshots} status={statusFilter} setStatus={setStatusFilter} selected={selectedId} setSelected={setSelectedId} current={current} details={details} />}
          {active === 'alerts' && <MonitoringPage api={api} onRefresh={refresh} onOpenDevice={openDevice} alerts={alerts} events={events} />}
          {active === 'operations' && <OperationsPage api={api} devices={devices} />}
          {active === 'agents' && <AgentsPage api={api} />}
          {active === 'identity' && <IdentityPage api={api} devices={devices} refresh={refresh} />}
        </Content>
      </Layout>
    </Layout>
  </ConfigProvider>;
}

function Login({ onSubmit, error, busy }) {
  return <main className="login-page"><Card className="login-card" bordered>
    <div className="login-brand"><div className="brand-icon"><IconActivity size="large" /></div><div><b>Furnace</b><span>桌面运维中心</span></div></div>
    <Text type="tertiary" className="overline">FURNACE OPERATIONS</Text>
    <Title heading={3}>登录控制台</Title>
    <Text type="tertiary">统一管理终端状态、告警和运维任务。</Text>
    <form className="login-form" onSubmit={onSubmit}>
      <label>用户名<Input name="username" autoComplete="username" autoFocus placeholder="请输入管理用户名" /></label>
      <label>密码<Input name="password" type="password" autoComplete="current-password" placeholder="请输入管理密码" /></label>
      {error && <Text type="danger">{error}</Text>}
      <Button htmlType="submit" theme="solid" type="primary" loading={busy} block>进入控制台</Button>
    </form>
    <Text type="tertiary" size="small">登录信息仅保存在当前标签页，关闭页面后失效。</Text>
  </Card></main>;
}

function DevicesPage({ api, onRefresh, devices, total, online, alerts, groups, tags, groupFilter, setGroupFilter, tagFilter, setTagFilter, query, setQuery, searching, status, setStatus, selected, setSelected, current, details }) {
  const [osFilter,setOsFilter]=useState('all'); const [changeFilter,setChangeFilter]=useState('all'); const [sort,setSort]=useState('recent');
  const [favorites,setFavorites]=useState(()=>{try{return new Set(JSON.parse(localStorage.getItem(FAVORITES_KEY)||localStorage.getItem('furnace-semi.favorites')||'[]'));}catch{return new Set();}});
  const osOptions=[...new Set(devices.map((v)=>v.os_name).filter(Boolean))].sort();
  const visible=devices.filter((v)=>(osFilter==='all'||v.os_name===osFilter)&&(changeFilter==='all'||(changeFilter==='changed'?v.part_change_versions>0:v.part_change_versions===0))).slice();
  if(sort==='name')visible.sort((a,b)=>(a.note||a.hostname||'').localeCompare(b.note||b.hostname||'','zh-CN'));
  else if(sort==='online')visible.sort((a,b)=>Number(isOnline(b))-Number(isOnline(a)));
  else if(sort==='snapshots')visible.sort((a,b)=>b.snapshot_count-a.snapshot_count);
  else if(sort==='cpu')visible.sort((a,b)=>(b.cpu_percent||0)-(a.cpu_percent||0));
  else if(sort==='memory')visible.sort((a,b)=>(b.memory_percent||0)-(a.memory_percent||0));
  if(sort==='favorite')visible.sort((a,b)=>Number(favorites.has(b.client_id))-Number(favorites.has(a.client_id)));
  function toggleFavorite(id){setFavorites((old)=>{const next=new Set(old);next.has(id)?next.delete(id):next.add(id);localStorage.setItem(FAVORITES_KEY,JSON.stringify([...next]));return next;});}
  const columns = [
    { title: '设备', dataIndex: 'hostname', render: (_, row) => <div className="device-row">
      <button className="device-cell" onClick={() => setSelected(row.client_id)}><span className={`state-dot ${isOnline(row) ? 'online' : ''}`} /><span><b>{row.note || row.hostname || '未命名设备'}</b><small>{row.manufacturer} {row.model}</small></span></button>
      <span className="device-memberships">{(row.groups||[]).map((group)=><Tag key={`g-${group.id}`} size="small" style={{background:group.color,color:'#10151b'}}>组 · {group.name}</Tag>)}{(row.tags||[]).map((tag)=><Tag key={`t-${tag.id}`} size="small" style={{background:tag.color,color:'#10151b'}}>{tag.name}</Tag>)}</span>
      <Button className="device-favorite" theme="borderless" size="small" aria-label={favorites.has(row.client_id)?'取消收藏':'收藏'} title={favorites.has(row.client_id)?'取消收藏':'收藏'} icon={favorites.has(row.client_id)?<IconStar />:<IconStarStroked />} onClick={(event)=>{event.stopPropagation?.();toggleFavorite(row.client_id);}} />
    </div> },
    { title: '系统', dataIndex: 'os_name', render: (value) => value || '—' },
    { title: '客户端', dataIndex: 'app_version', render: (value, row) => <Space><Tag color={row.client_kind === 'probe' ? 'blue' : 'grey'}>{row.client_kind === 'probe' ? 'agnet' : '桌面端'}</Tag><span>{value || '—'}</span></Space> },
    { title: 'CPU / 内存', render: (_, row) => `${row.cpu_percent == null ? '—' : `${row.cpu_percent.toFixed(1)}%`} / ${row.memory_percent == null ? '—' : `${row.memory_percent.toFixed(1)}%`}` },
    { title: '最近上报', dataIndex: 'last_seen', render: humanTime },
    { title: '状态', render: (_, row) => <Tag color={isOnline(row) ? 'green' : 'grey'}>{isOnline(row) ? '在线' : '离线'}</Tag> },
  ];
  return <>
    <div className="page-heading"><div><Text className="overline">ENDPOINTS</Text><Title heading={2}>设备中心</Title><Text type="tertiary">设备健康状态、客户端版本和近期上报情况。</Text></div></div>
    <div className="stat-grid">
      <Stat label="设备总数" value={total} icon={<IconDesktop />} />
      <Stat label="当前在线" value={online} tone="green" icon={<IconCloud />} />
      <Stat label="当前告警" value={alerts} tone={alerts ? 'orange' : 'blue'} icon={<IconAlertTriangle />} />
      <Stat label="在线率" value={total ? `${Math.round(online * 100 / total)}%` : '—'} icon={<IconHistory />} />
    </div>
    <Card className="data-card" bordered>
      <div className="card-toolbar"><div><Title heading={5}>终端列表</Title><Text type="tertiary">共 {total} 台 · 当前显示 {devices.length} 台</Text></div><Space>
        <Input prefix={<IconSearch />} value={query} onChange={setQuery} placeholder="搜索设备、软件、序列号或编号" showClear />
        <Select value={status} onChange={setStatus} optionList={[{ label: '全部状态', value: 'all' }, { label: '在线', value: 'online' }, { label: '离线', value: 'offline' }]} />
        <Select value={groupFilter} onChange={setGroupFilter} optionList={[{label:'全部分组',value:'all'},...groups.map((item)=>({label:item.name,value:String(item.id)}))]} />
        <Select value={tagFilter} onChange={setTagFilter} optionList={[{label:'全部标签',value:'all'},...tags.map((item)=>({label:item.name,value:String(item.id)}))]} />
        <Select value={osFilter} onChange={setOsFilter} optionList={[{label:'全部系统',value:'all'},...osOptions.map((v)=>({label:v,value:v}))]}/>
        <Select value={changeFilter} onChange={setChangeFilter} optionList={[{label:'全部变更',value:'all'},{label:'有部件更换',value:'changed'},{label:'无部件更换',value:'unchanged'}]}/>
        <Select value={sort} onChange={setSort} optionList={[{label:'最近上报',value:'recent'},{label:'名称',value:'name'},{label:'在线优先',value:'online'},{label:'快照数',value:'snapshots'},{label:'CPU 使用率',value:'cpu'},{label:'内存使用率',value:'memory'},{label:'收藏优先',value:'favorite'}]}/>
      </Space></div>
      {query && <Text type="tertiary" size="small" className="search-hint">{searching ? '正在搜索历史快照中的软件和序列号…' : '搜索包含当前设备字段及全部历史快照里的程序名称、部件名称和序列号'}</Text>}
      <Table className="devices-table" columns={columns} dataSource={visible} rowKey="client_id" pagination={tablePagination(20)} onRow={(row) => ({ onClick: () => setSelected(row.client_id), className: selected === row.client_id ? 'selected-row' : '' })} empty={<Empty title="没有匹配设备" description="调整搜索内容或筛选条件后重试。" />} />
    </Card>
    <SideSheet
      visible={Boolean(current)}
      onCancel={() => setSelected('')}
      width="min(1040px, calc(100vw - 72px))"
      className="device-side-sheet"
      title={current && <div className="side-sheet-title"><span className={`state-dot ${isOnline(current) ? 'online' : ''}`} /><div><b>{current.note || current.hostname || '未命名设备'}</b><small>{[current.manufacturer, current.model].filter(Boolean).join(' ') || '设备信息待采集'}</small></div><Tag color={isOnline(current) ? 'green' : 'grey'}>{isOnline(current) ? '在线' : '离线'}</Tag></div>}
    >
      {current && <DeviceDetail api={api} onRefresh={onRefresh} onDeleted={() => setSelected('')} current={current} details={details} />}
    </SideSheet>
  </>;
}

function DeviceDetail({ api, onRefresh, onDeleted, current, details }) {
  const [tab, setTab] = useState('telemetry');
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
  const [note,setNote]=useState(current.note||'');
  const [assetCode,setAssetCode]=useState(current.asset_code||'');
  const [userName,setUserName]=useState(current.user_name||'');
  useEffect(()=>setNote(current.note||''),[current.client_id,current.note]);
  useEffect(()=>{setAssetCode(current.asset_code||'');setUserName(current.user_name||'');},[current.client_id,current.asset_code,current.user_name]);
  // 展开快照历史不需要额外请求；useMemo 保持数组引用稳定，避免详情页重复拉取。
  const snapshots = useMemo(() => details?.snapshots || [], [details]);
  // 换设备时回到默认标签并清空对比，避免沿用上一台设备的状态。
  useEffect(() => {
    setTab('telemetry');
    setComparison(null);
    setSnapshotFrom('');
    setSnapshotTo('');
  }, [current.client_id]);

  // 静态资产类标签依赖最新快照；与实时/网络/事件的请求拆开，避免快照到达后重复拉取。
  useEffect(() => {
    if (!['hardware', 'serials', 'parts', 'software'].includes(tab)) return undefined;
    const latest = snapshots[0];
    if (!latest) { setPayload(null); setChanges([]); return undefined; }
    let cancelled = false;
    setRequesting(true);
    Promise.all([
      api(`/api/snapshots/${latest.id}`),
      api(`/api/clients/${encodeURIComponent(current.client_id)}/changes`),
    ]).then(([snapshot, history]) => {
      if (cancelled) return;
      setPayload(snapshot.payload);
      setChanges(history.changes || []);
    }).catch((error) => { if (!cancelled) Toast.error({ content: errorText(error) }); })
      .finally(() => { if (!cancelled) setRequesting(false); });
    return () => { cancelled = true; setRequesting(false); };
  }, [api, current.client_id, snapshots, tab]);

  useEffect(() => {
    if (!['telemetry', 'network', 'events', 'overview'].includes(tab)) return undefined;
    let cancelled = false;
    setRequesting(true);
    const load = async () => {
      try {
        if (tab === 'telemetry') {
          const limits = { recent: 120, hours6: 720, retained: 2000 };
          const result = await api(`/api/clients/${encodeURIComponent(current.client_id)}/telemetry?limit=${limits[telemetryRange]}`);
          if (!cancelled) setTelemetry(result.samples || []);
        } else if (tab === 'network') {
          const result = await api(`/api/clients/${encodeURIComponent(current.client_id)}/network-statistics/samples?period=${period}`);
          if (!cancelled) setNetwork(result);
        } else if (tab === 'events') {
          const result = await api(`/api/clients/${encodeURIComponent(current.client_id)}/events`);
          if (!cancelled) setEvents(result.events || []);
        } else {
          const requests = [api(`/api/clients/${encodeURIComponent(current.client_id)}/telemetry?limit=1`)];
          if (current.client_kind === 'probe') requests.push(api(`/api/clients/${encodeURIComponent(current.client_id)}/agnet-status`));
          const [telemetryResult, statusResult] = await Promise.all(requests);
          if (!cancelled) { setTelemetry(telemetryResult.samples || []); setAgnetStatus(statusResult || null); }
        }
      } catch (error) { if (!cancelled) Toast.error({ content: errorText(error) }); }
      finally { if (!cancelled) setRequesting(false); }
    };
    void load();
    return () => { cancelled = true; setRequesting(false); };
  }, [api, current.client_id, current.client_kind, period, tab, telemetryRange]);

  const nav = [
    ['telemetry', '实时状态'], ['overview', '概况'], ['hardware', '硬件配置'], ['serials', '序列号'], ['parts', '部件更换'],
    ['network', '网络统计'], ['software', '软件更新'], ['events', '事件'], ['history', '快照历史'],
  ];
  async function saveNote(){try{await api(`/api/admin/clients/${encodeURIComponent(current.client_id)}/note`,{method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify({note})});Toast.success('设备备注已保存');await onRefresh();}catch(error){Toast.error(errorText(error));}}
  async function saveAsset(){try{await api(`/api/admin/clients/${encodeURIComponent(current.client_id)}/asset-overrides`,{method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify({asset_code:assetCode,user_name:userName})});Toast.success('资产信息已保存');await onRefresh();}catch(error){Toast.error(errorText(error));}}
  async function removeDevice(){try{await api(`/api/admin/clients/${encodeURIComponent(current.client_id)}`,{method:'DELETE'});Toast.success('设备及历史记录已删除');onDeleted();await onRefresh();}catch(error){Toast.error(errorText(error));}}
  async function exportSnapshot(){const latest=details?.snapshots?.[0];if(!latest){Toast.warning('该设备暂无快照');return;}try{const data=await api(`/api/snapshots/${latest.id}`);const blob=new Blob([JSON.stringify(data,null,2)],{type:'application/json'});const url=URL.createObjectURL(blob);const a=document.createElement('a');a.href=url;a.download=`${current.note||current.hostname||current.client_id}-${latest.id}.json`;a.click();URL.revokeObjectURL(url);}catch(error){Toast.error(errorText(error));}}
  return <section className="device-detail-workspace">
    <div className="device-command-bar">
      <div className="device-command-field"><Text type="tertiary" size="small">设备备注</Text><Space.Compact><Input value={note} onChange={setNote} placeholder="备注名（可选）" /><Button theme="solid" type="primary" onClick={saveNote} disabled={note===(current.note||'')}>保存</Button></Space.Compact></div>
      <div className="device-command-field asset-command-field"><Text type="tertiary" size="small">资产信息</Text><Space.Compact><Input value={userName} onChange={setUserName} placeholder="使用人" /><Input value={assetCode} onChange={setAssetCode} placeholder="资产编码" /><Button onClick={saveAsset} disabled={assetCode===(current.asset_code||'')&&userName===(current.user_name||'')}>保存</Button></Space.Compact></div>
      <ButtonGroup className="device-command-actions"><Button icon={<IconHistory />} onClick={exportSnapshot}>导出快照</Button><Button type="danger" onClick={()=>confirmDanger({title:'删除设备及历史',content:`确定删除“${current.note||current.hostname||current.client_id}”及其全部快照和遥测吗？`,onOk:removeDevice})}>删除设备</Button></ButtonGroup>
    </div>
    <div className="detail-navigation">
      <Tabs className="detail-tabs" type="button" size="small" activeKey={tab} onChange={setTab} tabList={nav.map(([itemKey, label]) => ({ itemKey, tab: label }))} />
    {tab === 'network' ? <NetworkView data={network} period={period} setPeriod={setPeriod} loading={requesting} /> : <Spin spinning={requesting}>
      {tab === 'overview' && <OverviewView current={current} snapshots={snapshots} agnetStatus={agnetStatus} telemetry={telemetry.at(-1)?.payload} />}
      {tab === 'hardware' && <HardwareView hardware={payload?.hardware} />}
      {tab === 'serials' && <SerialTable serials={payload?.serials} assetCode={current.asset_code} matchedSerial={current.asset_matched_serial} />}
      {tab === 'parts' && <RecordsTable title="部件更换记录" columns={[{ title: '项目', dataIndex: 'path', render: readableFieldPath }, { title: '类型', dataIndex: 'kind', render: (v) => <Tag>{({added:'新增',removed:'移除',changed:'变更'})[v]||v}</Tag> }, { title: '变更前', dataIndex: 'before', render: displayJson }, { title: '变更后', dataIndex: 'after', render: displayJson }, { title: '快照版本', dataIndex: 'snapshot_id', render:(v)=>`#${v}` }, { title: '发生时间', dataIndex: 'uploaded_at', render: humanTime }]} records={changes} empty="暂无部件变更记录" />}
      {tab === 'telemetry' && <TelemetryView samples={telemetry} range={telemetryRange} setRange={setTelemetryRange} />}
      {tab === 'software' && <SoftwareView hardware={payload?.hardware} />}
      {tab === 'events' && <RecordsTable title="设备事件" columns={[{ title: '类型', dataIndex: 'kind', render: (v) => <Tag color={statusTone(v)}>{eventName(v)}</Tag> }, { title: '发生时间', dataIndex: 'occurred_at', render: humanTime }]} records={events} empty="暂无设备事件" />}
      {tab === 'history' && <Card className="inner-card" bordered>
        <div className="card-toolbar"><Title heading={5}>快照历史 <Text type="tertiary">{snapshots.length}</Text></Title><Space>
          <Select value={snapshotFrom} placeholder="选择基准版本" onChange={setSnapshotFrom} optionList={snapshots.map((item) => ({ value: String(item.id), label: `#${item.id} · ${humanTime(item.uploaded_at)}` }))} />
          <Select value={snapshotTo} placeholder="选择对比版本" onChange={setSnapshotTo} optionList={snapshots.map((item) => ({ value: String(item.id), label: `#${item.id} · ${humanTime(item.uploaded_at)}` }))} />
          <Button disabled={!snapshotFrom || !snapshotTo || snapshotFrom === snapshotTo} onClick={async () => { try { setComparison(await api(`/api/compare?from=${snapshotFrom}&to=${snapshotTo}`)); } catch (error) { Toast.error(errorText(error)); } }}>比较快照</Button>
        </Space></div>
        <RecordsTable title="版本" columns={[{ title: '版本', dataIndex: 'id', render: (v) => `#${v}` }, { title: '客户端版本', dataIndex: 'app_version' }, { title: '上传时间', dataIndex: 'uploaded_at', render: humanTime }, { title: '部件变更', dataIndex: 'change_count' }, { title: '重复快照', dataIndex: 'duplicate', render: (v) => v ? '是' : '否' }]} records={snapshots} empty="设备尚无快照" />
        {comparison && <RecordsTable title="版本差异" columns={[{ title: '路径', dataIndex: 'path' }, { title: '变更', dataIndex: 'kind' }, { title: '之前', dataIndex: 'before', render: displayJson }, { title: '之后', dataIndex: 'after', render: displayJson }]} records={comparison.changes || []} empty="两个版本没有差异" />}
      </Card>}
    </Spin>}
    </div>
  </section>;
}

function displayJson(value) {
  if (value == null || value === '') return '—';
  if (Array.isArray(value)) return value.map(displayJson).join('、');
  if (typeof value === 'object') return Object.entries(value).map(([key,item])=>`${readableFieldPath(key)}：${displayJson(item)}`).join('；');
  return String(value);
}
function formatPercent(value) { return value == null || !Number.isFinite(Number(value)) ? '—' : `${Number(value).toFixed(1)}%`; }
// 后端返回的状态与动作都是英文枚举，界面统一翻译，避免中文界面里夹杂英文。
const TASK_KINDS = { collect: '立即采集', network_test: '网络检测', diagnostics: '诊断信息', service_status: '服务状态', update: '检查更新', restart: '重启服务' };
const TASK_STATUS = { queued: '待执行', issued: '已下发', running: '执行中', done: '已完成', failed: '失败' };
const AUDIT_ACTIONS = {
  group_create: '新建分组', group_delete: '删除分组', group_add_device: '分组加入设备', group_remove_device: '分组移除设备',
  tag_create: '新建标签', tag_delete: '删除标签', tag_add_device: '设备添加标签', tag_remove_device: '设备移除标签',
  task_create: '创建任务', alert_ack: '确认告警', retention_save: '保存保留策略',
  software_baseline_create: '新建软件基线', software_baseline_delete: '删除软件基线',
};
function auditLabel(value) { return AUDIT_ACTIONS[value] || String(value || '操作').replaceAll('_', ' '); }
function taskKindLabel(value) { return TASK_KINDS[value] || String(value || '任务').replaceAll('_', ' '); }
function taskStatusLabel(value) { return TASK_STATUS[value] || String(value || '—'); }
// 告警只有 kind，没有文案字段；补一句人话说明，避免空列或被误写成通用占位。
const ALERT_HINTS = { offline: '超过离线阈值未上报', disk_low: '磁盘可用空间低于阈值', ping_failed: '连续 Ping 失败达到阈值' };
function eventName(value) { return ({ online:'恢复在线', offline:'设备离线', disk_low:'磁盘空间不足', alert_offline:'离线告警', alert_offline_cleared:'离线告警恢复', alert_ping_server:'服务器连通异常', alert_ping_server_cleared:'服务器连通恢复', alert_ping_gateway:'网关连通异常', alert_ping_gateway_cleared:'网关连通恢复', alert_ping_internet:'互联网连通异常', alert_ping_internet_cleared:'互联网连通恢复' })[value] || String(value || '事件').replaceAll('_', ' '); }
// 统一的事件/告警语义色:恢复=绿、告警=红、磁盘/离线=橙、常规=蓝。
function statusTone(value) {
  const key = String(value || '');
  if (/(cleared|^online$|^done$|^健康$)/.test(key) || key === 'true' || key === '成功') return 'green';
  if (/(alert|^offline$|^failed$|^失败$)/.test(key) || key === 'false') return 'red';
  if (/(disk|^警告$)/.test(key)) return 'orange';
  return 'blue';
}
function InfoCard({ title, description, items, column = 2, className = '', layout = 'vertical', bordered = false }) {
  const data = items.filter(Boolean).map(([key, value, span]) => ({ key, value: value ?? '—', ...(span ? { span } : {}) }));
  const responsiveColumn = typeof column === 'number' ? { xs: 1, sm: 2, md: column } : column;
  return <Card className={`inner-card info-card ${className}`} bordered><div className="card-toolbar"><div><Title heading={5}>{title}</Title>{description && <Text type="tertiary" size="small">{description}</Text>}</div></div><Descriptions className="info-descriptions" size="small" layout={layout} bordered={bordered} align="left" column={responsiveColumn} data={data} /></Card>;
}
function SectionHeading({ title, description, extra }) {
  return <div className="section-heading"><div><Title heading={5}>{title}</Title>{description && <Text type="tertiary" size="small">{description}</Text>}</div>{extra}</div>;
}
function OverviewView({ current, snapshots, agnetStatus, telemetry }) {
  const identity = [
    ['设备名称', current.note || current.hostname || '未命名设备'],
    ['主机名', current.hostname || '—'],
    ['设备类型', current.client_kind === 'probe' ? 'agnet 后台节点' : '桌面客户端'],
    ['厂商 / 型号', [current.manufacturer,current.model].filter(Boolean).join(' ') || '—'],
    ['操作系统', current.os_name || '—'],
    ['使用人', current.user_name || '—'],
    ['资产编码', current.asset_code || '—'],
    ['资产匹配', current.asset_match_state === 'matched' ? '序列号已匹配' : current.asset_match_state === 'ambiguous' ? '存在多个匹配，待确认' : current.asset_match_state === 'unmatched' ? '未匹配到资产' : current.asset_match_state === 'no_serial' ? '未采集整机序列号' : '未同步'],
    ...(current.asset_matched_serial ? [['匹配序列号', current.asset_matched_serial]] : []),
  ];
  const runtime = [
    ['当前状态', <Tag color={isOnline(current) ? 'green' : 'grey'}>{isOnline(current) ? '在线' : '离线'}</Tag>],
    ['最近上报', humanTime(current.last_seen)],
    ['客户端版本', current.app_version || '—'],
    ['硬件快照', `${snapshots.length} 个版本`],
    ['部件变更', `${current.part_change_versions || 0} 个版本`],
    ...(agnetStatus ? [['agnet 服务', `${agnetStatus.service || '—'} · 自动更新${agnetStatus.auto_update ? '已开启' : '已关闭'}`]] : []),
  ];
  const telemetryItems = telemetry ? [
    ['CPU 使用率', formatPercent(telemetry.cpu?.usage_percent)],
    ['内存使用率', `${formatPercent(telemetry.memory?.usage_percent)} · ${formatBytes(telemetry.memory?.used_bytes)} / ${formatBytes(telemetry.memory?.total_bytes)}`, 2],
    ['Wi-Fi', telemetry.wifi?.ssid || '未连接'],
    ['电池', telemetry.battery?.charge_percent==null ? '未检测到' : `${formatPercent(telemetry.battery.charge_percent)} · ${telemetry.battery.state || '—'}`],
  ] : [];
  return <>
    <SectionHeading title="设备概况" description="身份、连接状态与采集覆盖，一屏内完成核对" />
    <InfoCard title="设备身份" description="用于识别终端与核对资产归属" items={identity} column={3} layout="vertical" bordered className="overview-card" />
    <InfoCard title="运行状态" description="最近连接、客户端和采集状态" items={runtime} column={3} layout="vertical" bordered className="overview-card" />
    {telemetry && <InfoCard title="最近遥测" description="最后一次采集到的资源状态" items={telemetryItems} column={3} layout="vertical" bordered className="overview-card" />}
  </>;
}
function HardwareView({ hardware }) {
  if (!hardware) return <Card className="inner-card" bordered><Empty title="暂无硬件快照" description="等待设备完成一次硬件信息采集。" /></Card>;
  const cpu=hardware.cpu||{}; const memory=hardware.memory||{}; const board=hardware.motherboard||{}; const os=hardware.os||{};
  const overview=[['整机', [hardware.computer?.manufacturer,hardware.computer?.model].filter(Boolean).join(' ')||'—'],['处理器',cpu.name||'—'],['内存',memory.total_bytes?formatBytes(memory.total_bytes):'—'],['主板', [board.manufacturer,board.product].filter(Boolean).join(' ')||'—'],['操作系统',os.name||'—'],['采集耗时',hardware.elapsed_ms?`${hardware.elapsed_ms} ms`:'—']];
  const diskRows=(hardware.disks||[]).map((disk,index)=>({id:index,name:disk.model||`磁盘 ${index+1}`,kind:[disk.media,disk.bus].filter(Boolean).join(' · ')||'—',capacity:disk.size_bytes?formatBytes(disk.size_bytes):'—',health:disk.health||'未知',partitions:(disk.partitions||[]).map((p)=>`${p.letter} ${formatBytes(p.total_bytes-p.free_bytes)} / ${formatBytes(p.total_bytes)}`).join(' · ')||'—'}));
  const memoryRows=(memory.modules||[]).map((item,index)=>({id:index,slot:item.slot||`插槽 ${index+1}`,spec:[item.kind,item.capacity_bytes&&formatBytes(item.capacity_bytes),item.configured_mts&&`${item.configured_mts} MT/s`].filter(Boolean).join(' · ')||'—',vendor:item.manufacturer||'—'}));
  const gpuRows=(hardware.gpus||[]).map((gpu,index)=>({id:index,name:gpu.name||`显卡 ${index+1}`,vendor:gpu.vendor||'—',vram:gpu.vram_bytes?formatBytes(gpu.vram_bytes):'—',driver:gpu.driver_version||'—'}));
  const networkRows=(hardware.network||[]).map((item,index)=>({id:index,name:item.name||`网卡 ${index+1}`,state:item.connected?'已连接':'未连接',speed:item.speed_mbps?`${item.speed_mbps} Mbps`:'—',mac:item.mac_address||'—',address:item.ip_addresses?.join(' · ')||'—',wifi:item.wifi?.ssid||'—',wireless:item.wifi?[`信号 ${item.wifi.signal_percent ?? '—'}%`,`信道 ${item.wifi.channel ?? '—'}`,`${item.wifi.rx_mbps ?? '—'} / ${item.wifi.tx_mbps ?? '—'} Mbps`].join(' · '):'—'}));
  const displayRows=(hardware.displays||[]).map((item,index)=>({
    id:index,
    name:item.name||`显示器 ${index+1}`,
    primary:item.primary,
    manufacturer:item.manufacturer||'—',
    serial:item.serial||'—',
    made:item.manufactured||'—',
    panel:[item.diagonal_inch&&`${item.diagonal_inch} 英寸`,item.width_mm&&item.height_mm&&`${item.width_mm} × ${item.height_mm} mm`].filter(Boolean).join(' · ')||'—',
    resolution:[item.width&&`${item.width} × ${item.height}`,item.refresh_hz&&`${item.refresh_hz} Hz`].filter(Boolean).join(' · ')||'—',
    native:item.native_width&&item.native_height?`${item.native_width} × ${item.native_height}`:'—',
    iface:[item.input_type,item.edid_version&&`EDID ${item.edid_version}`].filter(Boolean).join(' · ')||'—',
  }));
  const audioRows=(hardware.audio||[]).map((item,index)=>({id:index,name:item.name||`音频设备 ${index+1}`}));
  return <>
    <SectionHeading title="硬件配置" description="摘要、计算平台、存储与外设按类别展开" />
    <InfoCard title="硬件摘要" items={overview} column={3} bordered className="hardware-summary structured-card" />
    <div className="hardware-two-col"><InfoCard title="处理器" column={2} bordered className="structured-card" items={[['型号',cpu.name||'—'],['核心 / 线程',`${cpu.cores||'—'} / ${cpu.threads||'—'}`],['基础 / 最大频率',`${cpu.base_mhz?`${cpu.base_mhz} MHz`:'—'} / ${cpu.max_mhz?`${cpu.max_mhz} MHz`:'—'}`],['插槽',cpu.socket||'—']]} /><InfoCard title="主板与 BIOS" column={2} bordered className="structured-card" items={[['主板',[board.manufacturer,board.product].filter(Boolean).join(' ')||'—'],['BIOS 厂商',board.bios_vendor||'—'],['BIOS 版本',board.bios_version||'—'],['BIOS 日期',board.bios_date||'—']]} /></div>
    <RecordsTable title={`内存 · ${memoryRows.length} 条`} columns={[{title:'插槽',dataIndex:'slot'},{title:'规格',dataIndex:'spec'},{title:'厂商',dataIndex:'vendor'}]} records={memoryRows} empty="未采集到内存条明细" />
    <RecordsTable title={`磁盘 · ${diskRows.length} 块`} columns={[{title:'型号',dataIndex:'name'},{title:'类型 / 总线',dataIndex:'kind'},{title:'容量',dataIndex:'capacity'},{title:'健康',dataIndex:'health',render:(v)=><Tag color={v==='健康'?'green':v==='警告'?'orange':'grey'}>{v}</Tag>},{title:'分区使用量',dataIndex:'partitions'}]} records={diskRows} empty="未采集到磁盘信息" />
    <RecordsTable title={`显卡 · ${gpuRows.length} 块`} columns={[{title:'名称',dataIndex:'name'},{title:'厂商',dataIndex:'vendor'},{title:'显存',dataIndex:'vram'},{title:'驱动',dataIndex:'driver'}]} records={gpuRows} empty="未采集到显卡信息" />
    <RecordsTable title={`显示器 · ${displayRows.length} 台`} columns={[
      {title:'显示器',dataIndex:'name',render:(value,row)=><span>{value}{row.primary&&<Tag color="blue" size="small" style={{marginLeft:6}}>主屏</Tag>}</span>},
      {title:'厂商',dataIndex:'manufacturer'},
      {title:'序列号',dataIndex:'serial'},
      {title:'生产日期',dataIndex:'made'},
      {title:'面板尺寸',dataIndex:'panel'},
      {title:'当前分辨率',dataIndex:'resolution'},
      {title:'原生分辨率',dataIndex:'native'},
      {title:'接口 / EDID',dataIndex:'iface'},
    ]} records={displayRows} empty="未采集到显示器信息" />
    <RecordsTable title={`网络适配器 · ${networkRows.length} 个`} columns={[{title:'名称',dataIndex:'name'},{title:'状态',dataIndex:'state',render:(v)=><Tag color={v==='已连接'?'green':'grey'}>{v}</Tag>},{title:'MAC',dataIndex:'mac'},{title:'IP 地址',dataIndex:'address'},{title:'Wi-Fi',dataIndex:'wifi'},{title:'无线详情',dataIndex:'wireless'},{title:'链路速率',dataIndex:'speed'}]} records={networkRows} empty="未采集到物理网卡" />
    <div className="hardware-two-col"><RecordsTable title={`音频设备 · ${audioRows.length} 个`} columns={[{title:'名称',dataIndex:'name'}]} records={audioRows} empty="未采集到音频设备" /><Card className="inner-card structured-card" bordered><Title heading={5}>采集信息</Title><Descriptions className="info-descriptions" size="small" layout="vertical" bordered column={{xs:1,sm:3}} align="left" data={[['采集时间', hardware.collected_at ? humanTime(hardware.collected_at) : '—'],['采集耗时',hardware.elapsed_ms ? `${hardware.elapsed_ms} ms` : '—'],['采集异常',(hardware.errors||[]).length ? `${hardware.errors.length} 项` : '无']].map(([key,value])=>({key,value}))} />{(hardware.errors||[]).length>0&&<Collapse className="hardware-collapse"><Collapse.Panel itemKey="errors" header="查看采集异常">{hardware.errors.map((item,index)=><div className="collect-error" key={index}><b>{item.section||'未知项目'}</b><span>{item.message||'采集失败'}</span></div>)}</Collapse.Panel></Collapse>}</Card></div>
  </>;
}
function SoftwareView({ hardware }) {
  if (!hardware) return <Card className="inner-card" bordered><Empty title="暂无软件快照" description="等待设备完成一次硬件信息采集。" /></Card>;
  const uniqueBy=(items,keyOf)=>[...new Map(items.map((item)=>[keyOf(item),item])).values()];
  const programs=uniqueBy(hardware.installed_programs||[],(item)=>[item.name,item.version,item.publisher].map((v)=>String(v||'').trim().toLocaleLowerCase()).join('|')).map((item,index)=>({id:index,name:item.name||'未命名程序',version:item.version||'—',publisher:item.publisher||'—',installed:item.installed_on||'—'}));
  const hotfixes=uniqueBy(hardware.hotfixes||[],(item)=>String(item.hotfix_id||item.id||item.description||'').trim().toLocaleLowerCase()).map((item,index)=>({id:index,hotfix:item.hotfix_id||item.id||'—',description:item.description||'—',installed:item.installed_on||'—'}));
  return <><div className="stat-grid software-summary"><Stat label="已安装程序" value={`${programs.length} 项`} icon={<IconDesktop />} /><Stat label="Windows 更新" value={`${hotfixes.length} 项`} tone="green" icon={<IconHistory />} /><Stat label="采集时间" value={hardware.collected_at ? humanTime(hardware.collected_at) : '—'} tone="blue" icon={<IconRefresh />} /></div><Collapse className="software-collapse" defaultActiveKey={['programs','hotfixes']}><Collapse.Panel itemKey="programs" header={`已安装程序 · ${programs.length} 项`}><Table columns={[{title:'程序名称',dataIndex:'name'},{title:'版本',dataIndex:'version'},{title:'发布者',dataIndex:'publisher'},{title:'安装日期',dataIndex:'installed'}]} dataSource={programs} rowKey="id" pagination={tablePagination(20)} empty={<Empty title="未采集到已安装程序"/>}/></Collapse.Panel><Collapse.Panel itemKey="hotfixes" header={`Windows 更新 · ${hotfixes.length} 项`}><Table columns={[{title:'KB 编号',dataIndex:'hotfix'},{title:'说明',dataIndex:'description'},{title:'安装日期',dataIndex:'installed'}]} dataSource={hotfixes} rowKey="id" pagination={tablePagination(20)} empty={<Empty title="未采集到 Windows 更新"/>}/></Collapse.Panel></Collapse></>;
}
function flattenRows(value, prefix = '') {
  if (value == null) return [];
  if (typeof value !== 'object') return [[prefix || '值', String(value)]];
  if (Array.isArray(value)) return value.flatMap((item, index) => flattenRows(item, `${prefix}[${index + 1}]`));
  return Object.entries(value).flatMap(([key, item]) => flattenRows(item, prefix ? `${prefix} / ${key}` : key));
}
function ObjectTable({ title, value, empty }) {
  const rows = flattenRows(value);
  return <RecordsTable title={title} columns={[{ title: '项目', dataIndex: 'name' }, { title: '信息', dataIndex: 'value' }]} records={rows.map(([name, v], id) => ({ id, name, value: v }))} empty={empty} />;
}
function SerialTable({ serials, assetCode, matchedSerial }) {
  const rows = [];
  if (serials?.system_uuid) rows.push({ part:'整机',name:'系统 UUID',serial:serials.system_uuid });
  if (serials) for (const [part, value] of Object.entries(serials)) {
    if (part === 'system_uuid' || part === 'errors' || part.endsWith('_at') || part.endsWith('_ms')) continue;
    const items = Array.isArray(value) ? value : value ? [value] : [];
    const labels={computer:'整机',motherboard:'主板',bios:'BIOS',disks:'磁盘',memory:'内存',displays:'显示器'};
    for (const item of items) if (item && typeof item === 'object') rows.push({ part:labels[part]||part, name: item.name || '—', serial: item.serial || '—' });
  }
  const matches = (serial) => Boolean(matchedSerial && serial && String(serial).trim().toUpperCase() === String(matchedSerial).trim().toUpperCase());
  return <RecordsTable title="设备序列号" columns={[{ title: '部件', dataIndex: 'part' }, { title: '名称', dataIndex: 'name' }, { title: '序列号', dataIndex: 'serial' }, { title: '资产关联', render: (_, row) => matches(row.serial) ? <Tag color="green">资产编码 · {assetCode || '已匹配'}</Tag> : '—' }]} records={rows.map((row, id) => ({ ...row, id }))} empty="暂无序列号数据" />;
}
function readableFieldPath(value='') {
  const labels={hardware:'硬件',serials:'序列号',computer:'整机',motherboard:'主板',bios:'BIOS',cpu:'处理器',memory:'内存',modules:'内存条',disks:'磁盘',partitions:'分区',gpus:'显卡',displays:'显示器',network:'网卡',audio:'音频设备',name:'名称',manufacturer:'厂商',model:'型号',serial:'序列号',capacity_bytes:'容量',size_bytes:'容量',bus:'总线',media:'介质类型',health:'健康状态',driver_version:'驱动版本',native_width:'原生宽度',native_height:'原生高度',width:'宽度',height:'高度',refresh_hz:'刷新率',mac_address:'MAC 地址',ip_addresses:'IP 地址',ssid:'Wi-Fi 名称',signal_percent:'信号强度',channel:'信道',frequency_mhz:'频率',rx_mbps:'接收速率',tx_mbps:'发送速率',system_uuid:'系统 UUID'};
  return String(value).replace(/\[(\d+)\]/g,'.$1').split('.').map((part)=>labels[part]||(/^\d+$/.test(part)?`第 ${Number(part)+1} 项`:part)).join(' / ');
}
function EmptyHint({ title, description }) {
  return <Empty title={title} description={description} />;
}
function RecordsTable({ title, columns, records, empty }) {
  if (!records?.length) return <Card className="inner-card compact-empty-card" bordered><div className="card-toolbar"><Title heading={5}>{title}</Title></div><EmptyHint title={empty} /></Card>;
  return <Card className="inner-card" bordered><div className="card-toolbar"><Title heading={5}>{title}</Title></div><Table columns={columns} dataSource={records} rowKey={(row, index) => row.id ?? `${row.path || row.name || 'row'}-${index}`} pagination={tablePagination()} /></Card>;
}
function OperationsPage({ api, devices }) {
  const [tab,setTab]=useState('tasks');
  const [data,setData]=useState({groups:[],tags:[],tasks:[],software:[],baselines:[],baselineResults:[],audit:[],retention:{},rules:{},summary:{}});
  const [baselineResultId,setBaselineResultId]=useState('');
  const [selected,setSelected]=useState([]); const [probeQuery,setProbeQuery]=useState(''); const [probeStatus,setProbeStatus]=useState('all'); const [values,setValues]=useState({group:'',tag:'',device:'',tagDevice:'',baseline:'',program:'',version:'',mode:'required'}); const [saving,setSaving]=useState(false); const [pendingDelete,setPendingDelete]=useState(null);
  const val=(key,value)=>setValues((old)=>({...old,[key]:value}));
  const load=useCallback(async()=>{const [summary,groups,tags,tasks,software,baselines,baselineResults,retention,rules,audit]=await Promise.all([api('/api/admin/operations/summary'),api('/api/admin/groups'),api('/api/admin/tags'),api('/api/admin/tasks'),api('/api/software'),api('/api/admin/software-baselines'),api('/api/admin/software-baselines/results'),api('/api/admin/retention'),api('/api/admin/alert-rules'),api('/api/admin/audit')]);setData({summary,groups:groups.groups||[],tags:tags.tags||[],tasks:tasks.tasks||[],software:software.items||[],baselines:baselines.items||[],baselineResults:baselineResults.items||[],retention,rules,audit:audit.entries||[]});},[api]);
  useEffect(()=>{void load().catch((e)=>Toast.error(errorText(e)));},[load]);
  async function mutate(path,method='POST',body){setSaving(true);try{await api(path,{method,...(body===undefined?{}:{headers:{'Content-Type':'application/json'},body:JSON.stringify(body)})});await load();Toast.success('已保存');}catch(e){Toast.error(errorText(e));}finally{setSaving(false);}}
  async function deleteEntity(kind,item){
    setPendingDelete({kind,item});
  }
  async function confirmDelete(){
    if(!pendingDelete)return;
    const {kind,item}=pendingDelete; const label=kind==='group'?'分组':'标签';
    setSaving(true);
    try{await api(`/api/admin/${kind==='group'?'groups':'tags'}/${item.id}`,{method:'DELETE'});setPendingDelete(null);await load();Toast.success(`${label}已删除`);}
    catch(error){Toast.error(errorText(error));}
    finally{setSaving(false);}
  }
  async function saveNumbers(path,ids,keys){const body=Object.fromEntries(keys.map((key,i)=>[key,Number(document.getElementById(ids[i])?.value)]));await mutate(path,'PUT',body);}
  // 审计记录只存编号或枚举值，展示时翻译成设备名/任务类型，避免出现裸 UUID。
  const auditDetail = (value) => {
    if (!value) return '—';
    const device = devices.find((item) => item.client_id === value);
    if (device) return device.note || device.hostname || value;
    return TASK_KINDS[value] ? taskKindLabel(value) : value;
  };
  const tabs=[['tasks','批量任务'],['groups','分组与标签'],['software','软件基线'],['settings','策略设置'],['audit','操作审计']]; const probes=useMemo(()=>devices.filter((d)=>d.client_kind==='probe'),[devices]);
  const filteredProbes=useMemo(()=>{
    const keyword=probeQuery.trim().toLocaleLowerCase();
    return probes.filter((device)=>{
      if(probeStatus==='online'&&!isOnline(device)) return false;
      if(probeStatus==='offline'&&isOnline(device)) return false;
      return !keyword || [device.note,device.hostname,device.client_id,device.os_name].some((value)=>String(value||'').toLocaleLowerCase().includes(keyword));
    });
  },[probes,probeQuery,probeStatus]);
  useEffect(()=>setSelected((old)=>old.filter((id)=>probes.some((device)=>device.client_id===id))),[probes]);
  return <><div className="page-heading"><div><Text className="overline">OPERATIONS</Text><Title heading={2}>运维工作台</Title><Text type="tertiary">批量执行 agnet 任务，维护分组、标签、软件基线和服务策略。</Text></div><Tag color="blue">健康分 {data.summary.health_score??'—'}</Tag></div>
    <Tabs className="ops-tabs" type="line" size="small" activeKey={tab} onChange={setTab} tabList={tabs.map(([key,label])=>({itemKey:key,tab:label}))} />
    <Modal
      title={`删除${pendingDelete?.kind==='group'?'分组':'标签'}`}
      visible={Boolean(pendingDelete)}
      onOk={confirmDelete}
      onCancel={()=>!saving&&setPendingDelete(null)}
      okText="删除"
      cancelText="取消"
      confirmLoading={saving}
      okButtonProps={{type:'danger',theme:'solid'}}
    >
      确定删除“{pendingDelete?.item.name}”吗？设备本身不会被删除。
    </Modal>
    {tab==='tasks'&&<><Card className="inner-card" bordered><div className="card-toolbar"><div><Title heading={5}>创建批量任务</Title><Text type="tertiary">通过筛选和分页选择探针；已选择的设备会跨页保留，任务在 agnet 下次轮询时执行。</Text></div><Tag color={selected.length?'blue':'default'}>已选 {selected.length} 台</Tag></div>{probes.length?<><div className="ops-selection-toolbar"><Input value={probeQuery} onChange={setProbeQuery} prefix={<IconSearch/>} allowClear placeholder="搜索设备名称、编号或系统"/><Select value={probeStatus} onChange={setProbeStatus} optionList={[{value:'all',label:`全部探针 · ${probes.length}`},{value:'online',label:`仅在线 · ${probes.filter(isOnline).length}`},{value:'offline',label:`仅离线 · ${probes.filter((device)=>!isOnline(device)).length}`}]}/><Space wrap><Button size="small" onClick={()=>setSelected((old)=>[...new Set([...old,...filteredProbes.map((device)=>device.client_id)])])}>选择筛选结果</Button><Button size="small" onClick={()=>setSelected(probes.filter(isOnline).map((device)=>device.client_id))}>仅选在线</Button><Button size="small" onClick={()=>setSelected([])}>清空</Button></Space></div><Table className="ops-device-table" dataSource={filteredProbes} rowKey="client_id" rowSelection={{selectedRowKeys:selected,onChange:(keys)=>setSelected(keys),preserveSelectedRowKeys:true}} pagination={tablePagination(20)} columns={[{title:'探针',render:(_,device)=><div className="device-row"><i className={`state-dot ${isOnline(device)?'online':''}`}/><span className="ops-device-name">{device.note||device.hostname||device.client_id}<small>{device.hostname&&device.note?device.hostname:device.client_id}</small></span></div>},{title:'系统',dataIndex:'os_name',render:(value)=>value||'—'},{title:'最近上报',dataIndex:'last_seen',render:humanTime},{title:'状态',render:(_,device)=><Tag color={isOnline(device)?'green':'default'}>{isOnline(device)?'在线':'离线'}</Tag>}]} /></>:<Empty title="暂无可操作的 agnet" description="只有安装了 agnet 的设备会出现在批量任务中。"/>}<div className="task-actions">{[['collect','立即采集'],['network_test','网络检测'],['diagnostics','诊断信息'],['service_status','服务状态'],['update','检查更新'],['restart','重启服务']].map(([kind,label])=><Button key={kind} theme={kind==='collect'?'solid':'light'} type={kind==='collect'?'primary':'tertiary'} loading={saving} disabled={!selected.length} onClick={()=>mutate('/api/admin/tasks','POST',{kind,client_ids:selected})}>{label}</Button>)}</div></Card><RecordsTable title="最近任务" columns={[{title:'任务',render:(_,r)=>`#${r.id} · ${taskKindLabel(r.kind)}`},{title:'状态',dataIndex:'status',render:(v)=><Tag color={statusTone(v)}>{taskStatusLabel(v)}</Tag>},{title:'完成情况',render:(_,r)=>`${r.done||0} / ${r.targets||0}`},{title:'时间',dataIndex:'requested_at',render:humanTime},{title:'详情',dataIndex:'detail',render:(v)=>v||'—'}]} records={data.tasks} empty="暂无任务记录"/></>}
    {tab==='groups'&&<div className="ops-two-col"><Card className="inner-card" bordered><Title heading={5}>设备分组</Title><Text type="tertiary">按部门、地点或用途归类；设备中心可按分组筛选，便于批次巡检。</Text><div className="inline-create"><Input value={values.group} onChange={(v)=>val('group',v)} placeholder="输入分组名称"/><Button theme="solid" type="primary" loading={saving} onClick={()=>values.group.trim()&&mutate('/api/admin/groups','POST',{name:values.group})}>新建分组</Button></div><Select className="full-select" value={values.device} onChange={(v)=>val('device',v)} placeholder="选择待分配设备" optionList={devices.map((d)=>({value:d.client_id,label:d.note||d.hostname||d.client_id}))}/>{data.groups.map((g)=><div className="entity-row" key={g.id}><i style={{background:g.color}}/><b>{g.name}</b><Text type="tertiary">{g.device_count} 台</Text><Button size="small" disabled={!values.device} onClick={()=>mutate(`/api/admin/groups/${g.id}/members`,'POST',{client_id:values.device})}>加入</Button><Button size="small" type="tertiary" disabled={!values.device} onClick={()=>mutate(`/api/admin/groups/${g.id}/members`,'DELETE',{client_id:values.device})}>移除</Button><Button size="small" type="danger" onClick={(event)=>{event.stopPropagation();deleteEntity('group',g);}}>删除</Button></div>)}</Card>
      <Card className="inner-card" bordered><Title heading={5}>设备标签</Title><Text type="tertiary">标记负责人、用途或处理状态；标签可跨分组使用，也可在设备中心筛选。</Text><div className="inline-create"><Input value={values.tag} onChange={(v)=>val('tag',v)} placeholder="输入标签名称"/><Button theme="solid" type="primary" loading={saving} onClick={()=>values.tag.trim()&&mutate('/api/admin/tags','POST',{name:values.tag})}>新建标签</Button></div><Select className="full-select" value={values.tagDevice} onChange={(v)=>val('tagDevice',v)} placeholder="选择要添加标签的设备" optionList={devices.map((d)=>({value:d.client_id,label:d.note||d.hostname||d.client_id}))}/>{data.tags.map((t)=><div className="entity-row" key={t.id}><i style={{background:t.color}}/><b>{t.name}</b><Text type="tertiary">{t.device_count} 台</Text><Button size="small" disabled={!values.tagDevice} onClick={()=>mutate(`/api/admin/tags/${t.id}/members`,'POST',{client_id:values.tagDevice})}>添加到所选设备</Button><Button size="small" type="tertiary" disabled={!values.tagDevice} onClick={()=>mutate(`/api/admin/tags/${t.id}/members`,'DELETE',{client_id:values.tagDevice})}>从所选设备移除</Button><Button size="small" type="danger" onClick={(event)=>{event.stopPropagation();deleteEntity('tag',t);}}>删除</Button></div>)}</Card></div>}
    {tab==='software'&&<><div className="ops-software-layout"><RecordsTable title="软件安装情况（按软件归并）" columns={[{title:'软件',dataIndex:'name'},{title:'版本',dataIndex:'version',render:(v,row)=>row.versions?.length>1?`${row.versions.slice(0,3).join('、')}${row.versions.length>3?` 等 ${row.versions.length} 个版本`:''}`:v||'—'},{title:'厂商',dataIndex:'publisher'},{title:'设备数',dataIndex:'devices'}]} records={data.software.slice().sort((a,b)=>b.devices-a.devices)} empty="暂无软件数据"/><Card className="inner-card" bordered><Title heading={5}>软件基线</Title><Text type="tertiary">基线按软件完整名称（忽略大小写和多余空格）核验最新软件清单；仅检查，不会自动安装、卸载或阻止程序运行。未采集软件清单的旧版 agnet 会显示为“待采集”。</Text><div className="field-stack"><label>规则名称</label><Input value={values.baseline} onChange={(v)=>val('baseline',v)} placeholder="例如：办公终端标准"/></div><div className="field-stack"><label>软件名称</label><Input value={values.program} onChange={(v)=>val('program',v)} placeholder="输入完整软件名称"/></div><div className="field-stack"><label>指定版本 <span>可选</span></label><Input value={values.version} onChange={(v)=>val('version',v)} placeholder="例如：5.2.1"/></div><div className="field-stack"><label>规则</label><Select className="full-select" value={values.mode} onChange={(v)=>val('mode',v)} optionList={[{value:'required',label:'应安装'},{value:'blocked',label:'不应安装'}]}/></div><Button theme="solid" type="primary" loading={saving} disabled={!values.baseline.trim()||!values.program.trim()} onClick={()=>mutate('/api/admin/software-baselines','POST',{name:values.baseline,program_name:values.program,required_version:values.version,mode:values.mode})}>添加规则</Button>{data.baselines.map((b)=><div className="entity-row" key={b.id}><b>{b.name}</b><Text type="tertiary">{b.mode==='required'?'应安装':'不应安装'} · {b.program_name}{b.required_version?` · 版本 ${b.required_version}`:''}</Text><Button size="small" type="danger" onClick={()=>confirmDanger({title:'删除软件规则',content:`确定删除“${b.name}”吗？`,onOk:()=>mutate(`/api/admin/software-baselines/${b.id}`,'DELETE')})}>删除</Button></div>)}</Card></div><BaselineResults items={data.baselineResults} selectedId={baselineResultId} onSelect={setBaselineResultId}/></>}
    {tab==='settings'&&<div className="ops-two-col"><Card className="inner-card" bordered><Title heading={5}>告警阈值</Title><NumberField id="rule-offline" label="离线分钟数" value={data.rules.offline_minutes??5} min={2} max={10080}/><NumberField id="rule-disk" label="磁盘剩余百分比" value={data.rules.disk_free_percent??10} min={1} max={99}/><NumberField id="rule-ping" label="连续 Ping 失败次数" value={data.rules.ping_failures??3} min={1} max={100}/><Button loading={saving} onClick={()=>saveNumbers('/api/admin/alert-rules',['rule-offline','rule-disk','rule-ping'],['offline_minutes','disk_free_percent','ping_failures'])}>保存阈值</Button></Card><Card className="inner-card" bordered><Title heading={5}>数据保留</Title><NumberField id="retention-telemetry" label="遥测天数" value={data.retention.telemetry_days??90} min={7} max={3650}/><NumberField id="retention-events" label="事件天数" value={data.retention.events_days??365} min={30} max={3650}/><NumberField id="retention-snapshots" label="每设备快照上限" value={data.retention.snapshots_per_device??100} min={10} max={1000}/><Button loading={saving} onClick={()=>saveNumbers('/api/admin/retention',['retention-telemetry','retention-events','retention-snapshots'],['telemetry_days','events_days','snapshots_per_device'])}>保存保留策略</Button></Card></div>}
    {tab==='audit'&&<RecordsTable title="管理审计" columns={[{title:'时间',dataIndex:'created_at',render:humanTime},{title:'操作',dataIndex:'action',render:(v)=>auditLabel(v)},{title:'对象',dataIndex:'subject',render:(v)=>/^\d+$/.test(v||'')?`#${v}`:(v||'—')},{title:'详情',dataIndex:'detail',render:auditDetail}]} records={data.audit} empty="暂无审计记录"/>}
  </>;
}
function BaselineResults({ items, selectedId, onSelect }) {
  const selected = items.find((item) => String(item.id) === String(selectedId)) || items[0];
  if (!items.length) return <Card className="inner-card compact-empty-card" bordered><div className="card-toolbar"><Title heading={5}>基线核验结果</Title></div><EmptyHint title="尚未建立软件基线" description="创建规则后，系统会依据各设备最新的软件清单自动核验。" /></Card>;
  const status = { compliant: ['green', '符合'], noncompliant: ['red', '不符合'], unknown: ['grey', '待采集'] };
  return <Card className="inner-card" bordered>
    <div className="card-toolbar"><div><Title heading={5}>基线核验结果</Title><Text type="tertiary">依据每台 agnet 最新的软件清单核验；可在设备中心查看对应设备详情。</Text></div><Select value={String(selected?.id)} onChange={onSelect} optionList={items.map((item)=>({value:String(item.id),label:item.name}))}/></div>
    {selected && <><Descriptions className="structured-descriptions" size="small" layout="vertical" bordered column={{xs:1,sm:2,md:4}} align="left" data={[
      {key:'规则',value:`${selected.mode==='required'?'应安装':'不应安装'} · ${selected.program_name}${selected.required_version?` · ${selected.required_version}`:''}`},
      {key:'符合',value:<Tag color="green">{selected.summary.compliant} 台</Tag>},
      {key:'不符合',value:<Tag color="red">{selected.summary.noncompliant} 台</Tag>},
      {key:'待采集',value:<Tag color="grey">{selected.summary.unknown} 台</Tag>},
    ]}/>
    <Table className="baseline-result-table" dataSource={selected.devices} rowKey="client_id" pagination={tablePagination()} columns={[
      {title:'设备',dataIndex:'name'},
      {title:'结果',dataIndex:'status',render:(value)=><Tag color={status[value]?.[0]||'grey'}>{status[value]?.[1]||'未知'}</Tag>},
      {title:'说明',dataIndex:'reason'},
      {title:'已发现版本',dataIndex:'versions',render:(value)=>value?.length?value.join('、'):'—'},
      {title:'软件清单时间',dataIndex:'snapshot_at',render:humanTime},
    ]}/></>}
  </Card>;
}
function NumberField({id,label,value,min,max}) { return <label className="number-field">{label}<Input key={`${id}-${value}`} id={id} type="number" defaultValue={value} min={min} max={max}/></label>; }

function MonitoringPage({ api, onRefresh, onOpenDevice, alerts, events }) {
  const [view, setView] = useState('all');
  const rows = [
    ...(view !== 'events' ? alerts.map((row) => ({ ...row, monitorType: 'alert' })) : []),
    ...(view !== 'alerts' ? events.map((row) => ({ ...row, monitorType: 'event' })) : []),
  ].sort((a, b) => new Date(b.occurred_at || b.updated_at || 0) - new Date(a.occurred_at || a.updated_at || 0));
  const columns = [
    { title: '类别', dataIndex: 'monitorType', render: (value) => <Tag color={value === 'alert' ? 'orange' : 'blue'}>{value === 'alert' ? '待处理告警' : '事件'}</Tag> },
    { title: '动态', dataIndex: 'kind', render: (value) => eventName(value) },
    { title: '设备', dataIndex: 'name', render: (value) => <b>{value || '—'}</b> },
    { title: '说明', dataIndex: 'message', render: (value, row) => value || row.description || ALERT_HINTS[row.kind] || '—' },
    { title: '时间', render: (_, row) => humanTime(row.occurred_at || row.updated_at) },
    { title: '操作', render: (_, row) => <Space>
      {row.monitorType === 'alert' && <Button size="small" onClick={async () => { try { await api(`/api/admin/alerts/${encodeURIComponent(row.client_id)}/${encodeURIComponent(row.kind)}/ack`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ note: '' }) }); Toast.success('告警已确认'); await onRefresh(); } catch (error) { Toast.error(errorText(error)); } }}>确认</Button>}
      {onOpenDevice && <Button size="small" theme="borderless" disabled={!row.client_id} onClick={() => onOpenDevice(row.client_id)}>查看设备</Button>}
    </Space> },
  ];
  return <>
    <div className="page-heading"><div><Text className="overline">MONITORING</Text><Title heading={2}>告警</Title><Text type="tertiary">查看待处理风险、状态变化和恢复记录。</Text></div></div>
    <div className="monitoring-summary"><Stat label="待处理告警" value={alerts.length} tone={alerts.length ? 'orange' : 'green'} icon={<IconAlertTriangle />} /><Stat label="近期事件" value={events.length} tone="blue" icon={<IconHistory />} /></div>
    <Card className="data-card" bordered><div className="card-toolbar"><Tabs type="button" size="small" activeKey={view} onChange={setView} tabList={[{itemKey:'all',tab:`全部动态 · ${alerts.length+events.length}`},{itemKey:'alerts',tab:`待处理告警 · ${alerts.length}`},{itemKey:'events',tab:`事件记录 · ${events.length}`}]} /></div>
      <Table columns={columns} dataSource={rows} rowKey={(row,index)=>`${row.monitorType}-${row.client_id||''}-${row.kind||''}-${row.occurred_at||row.updated_at||index}`} pagination={tablePagination(20)} empty={<Empty title={view==='alerts'?'当前没有待处理告警':view==='events'?'暂无事件记录':'暂无告警或事件'} />} />
    </Card>
  </>;
}

function AgentsPage({api}) {
  const [keys,setKeys]=useState([]);const [proxy,setProxy]=useState({enabled:false,url:'https://proxy.9610000.xyz'});const [name,setName]=useState('');const [scope,setScope]=useState('single');const [autoUpdate,setAutoUpdate]=useState(false);const [created,setCreated]=useState(null);const [saving,setSaving]=useState(false);const origin=window.location.origin;
  const load=useCallback(async()=>{const [k,p]=await Promise.all([api('/api/admin/probe-keys'),api('/api/admin/agnet-proxy')]);setKeys(k.keys||[]);setProxy(p);},[api]);useEffect(()=>{void load().catch((e)=>Toast.error(errorText(e)));},[load]);
  async function mutate(run){setSaving(true);try{await run();await load();}catch(e){Toast.error(errorText(e));}finally{setSaving(false);}}
  async function create(){if(!name.trim()){Toast.warning('请输入密钥名称');return;}await mutate(async()=>{const r=await api('/api/admin/probe-keys',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({name,scope,server_url:origin,auto_update:autoUpdate})});setCreated({id:r.id,name,token:r.token});setName('');});}
  const command=(token)=>`Invoke-RestMethod -Uri '${origin}/api/probe/install/windows/${token}?server_url=${encodeURIComponent(origin)}' | Invoke-Expression`;
  async function show(id){try{setCreated(await api(`/api/admin/probe-keys/${id}`));}catch(e){Toast.error(errorText(e));}}
  const columns=[{title:'名称',dataIndex:'name'},{title:'用途',dataIndex:'scope',render:(v)=>v==='shared'?'通用密钥':'单台设备'},{title:'设备数',dataIndex:'device_count'},{title:'自动更新',dataIndex:'auto_update',render:(v,r)=><Switch checked={v} onChange={(checked)=>mutate(()=>api(`/api/admin/probe-keys/${r.id}`,{method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify({auto_update:checked})}))}/>},{title:'创建时间',dataIndex:'created_at',render:humanTime},{title:'操作',render:(_,r)=><Space><Button size="small" onClick={()=>show(r.id)}>安装命令</Button><Button size="small" type="danger" onClick={()=>confirmDanger({title:'撤销 agnet 密钥',content:`确定撤销“${r.name}”吗？已安装的该密钥探针将无法继续上报。`,onOk:()=>mutate(()=>api(`/api/admin/probe-keys/${r.id}`,{method:'DELETE'}))})}>撤销</Button></Space>}];
  return <><div className="page-heading"><div><Text className="overline">AGENT CONTROL</Text><Title heading={2}>节点管理</Title><Text type="tertiary">管理 agnet 安装密钥、自动更新策略和 GitHub 下载代理。</Text></div><Tag color="blue">{keys.length} 个密钥</Tag></div>
    <div className="ops-two-col agent-settings-grid"><Card className="inner-card" bordered><Title heading={5}>下载设置</Title><Text type="tertiary">代理仅用于从 GitHub 下载新版 agnet。</Text><div className="field-check"><Checkbox checked={proxy.enabled} onChange={(v)=>setProxy((p)=>({...p,enabled:v}))}>启用 GitHub 加速站</Checkbox></div><div className="field-stack"><label>加速站地址 <span>HTTPS</span></label><Input value={proxy.url} onChange={(v)=>setProxy((p)=>({...p,url:v}))} placeholder="https://proxy.example.com"/></div><Button theme="solid" type="primary" loading={saving} onClick={()=>mutate(()=>api('/api/admin/agnet-proxy',{method:'PUT',headers:{'Content-Type':'application/json'},body:JSON.stringify(proxy)}))}>保存下载设置</Button></Card>
    <Card className="inner-card" bordered><Title heading={5}>生成安装密钥</Title><div className="field-stack"><label>密钥名称</label><Input value={name} onChange={setName} placeholder="例如：财务部设备"/></div><div className="field-stack"><label>密钥用途</label><Select className="full-select" value={scope} onChange={setScope} optionList={[{value:'single',label:'单台设备'},{value:'shared',label:'通用密钥（批量装机）'}]}/></div><div className="field-check"><Checkbox checked={autoUpdate} onChange={setAutoUpdate}>自动更新 agnet</Checkbox><Text type="tertiary">开启后，使用此密钥安装的 agnet 会定期检查更新。</Text></div><Button theme="solid" type="primary" loading={saving} disabled={!name.trim()} onClick={create}>生成密钥和安装命令</Button></Card></div>
    {created?.token&&<Card className="inner-card secret-card" bordered><div className="card-toolbar"><div><Title heading={5}>安装命令 · {created.name}</Title><Text type="tertiary">请妥善保管密钥，命令仅包含 Windows 管理员 PowerShell。</Text></div><Button onClick={()=>setCreated(null)}>关闭</Button></div><pre>{command(created.token)}</pre><Space><Button theme="solid" type="primary" onClick={()=>navigator.clipboard.writeText(command(created.token)).then(()=>Toast.success('已复制命令')).catch(()=>Toast.error('复制失败'))}>复制安装命令</Button><Button onClick={()=>navigator.clipboard.writeText(created.token).then(()=>Toast.success('已复制密钥'))}>复制密钥</Button></Space></Card>}
    <RecordsTable title="已创建的密钥" columns={columns} records={keys} empty="尚未创建密钥"/>
  </>;
}

function IdentityPage({api,devices,refresh}) {
  const [candidates,setCandidates]=useState([]);const [distinct,setDistinct]=useState([]);const [merges,setMerges]=useState([]);const [loading,setLoading]=useState(false);const [section,setSection]=useState('candidates');const [mergeTargets,setMergeTargets]=useState({});const names=new Map(devices.map((d)=>[d.client_id,d.note||d.hostname||d.client_id]));
  const load=useCallback(async()=>{setLoading(true);try{const [a,b,c]=await Promise.all([api('/api/admin/identity/candidates'),api('/api/admin/identity/distinct'),api('/api/admin/identity/merges')]);setCandidates(a.candidates||[]);setDistinct(b.decisions||[]);setMerges(c.merges||[]);}catch(e){Toast.error(errorText(e));}finally{setLoading(false);}},[api]);useEffect(()=>{void load();},[load]);
  async function decide(path,body){try{await api(path,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});Toast.success('身份记录已更新');await Promise.all([load(),refresh()]);}catch(e){Toast.error(errorText(e));}}
  const cols=[{title:'设备 A',dataIndex:'left_id',render:(v)=><span>{names.get(v)||v}<small className="table-id">{v}</small></span>},{title:'设备 B',dataIndex:'right_id',render:(v)=><span>{names.get(v)||v}<small className="table-id">{v}</small></span>},{title:'匹配依据',dataIndex:'matched',render:(v)=>(v||[]).map((x)=><Tag key={x}>{x}</Tag>)},{title:'冲突',dataIndex:'conflicts',render:(v)=>(v||[]).map((x)=><Tag color="orange" key={x}>{x}</Tag>)},{title:'处理',render:(_,r)=><Space><Button size="small" onClick={()=>decide('/api/admin/identity/distinct',{left_id:r.left_id,right_id:r.right_id})}>判为不同</Button><Select className="merge-target" value={mergeTargets[r.left_id]||r.right_id} onChange={(v)=>setMergeTargets((old)=>({...old,[r.left_id]:v}))} optionList={[{value:r.left_id,label:`保留 ${names.get(r.left_id)||r.left_id}`},{value:r.right_id,label:`保留 ${names.get(r.right_id)||r.right_id}`}]} /><Button size="small" theme="solid" type="primary" onClick={()=>{const target_id=mergeTargets[r.left_id]||r.right_id;const source_id=target_id===r.left_id?r.right_id:r.left_id;confirmDanger({title:'合并设备历史',content:`将“${names.get(source_id)||source_id}”的快照和历史并入“${names.get(target_id)||target_id}”，此操作可撤销。`,onOk:()=>decide('/api/admin/identity/merges',{source_id,target_id})});}}>合并</Button></Space>}];
  return <><div className="page-heading"><div><Text className="overline">DEVICE IDENTITY</Text><Title heading={2}>身份整理</Title><Text type="tertiary">复核疑似重复设备；可以合并，也可判定为独立设备。</Text></div><Button icon={<IconRefresh/>} onClick={load} loading={loading}>重新扫描</Button></div>
    <Card className="identity-workspace" bordered><Tabs className="identity-tabs" type="button" size="small" activeKey={section} onChange={setSection} tabList={[{itemKey:'candidates',tab:`待复核 · ${candidates.length}`},{itemKey:'distinct',tab:`已判不同 · ${distinct.length}`},{itemKey:'merges',tab:`已合并 · ${merges.length}`}]} />
      {section==='candidates'&&<><Text type="tertiary" className="identity-help">设备编号、硬件序列号和有效网卡信息用于辅助判断。确认是同一台设备时选择保留项并合并；确认不同则记录为独立设备。</Text><RecordsTable title="疑似重复设备" columns={cols} records={candidates.map((v,i)=>({...v,id:`${v.left_id}-${v.right_id}-${i}`}))} empty="没有待复核的设备对"/></>}
      {section==='distinct'&&<RecordsTable title="判定为不同设备" columns={[{title:'设备 A',dataIndex:'left_name',render:(v,r)=>v||names.get(r.left_id)||r.left_id},{title:'设备 B',dataIndex:'right_name',render:(v,r)=>v||names.get(r.right_id)||r.right_id},{title:'时间',dataIndex:'created_at',render:humanTime},{title:'操作',render:(_,r)=><Button size="small" type="tertiary" onClick={async()=>{try{await api(`/api/admin/identity/distinct/${r.id}`,{method:'DELETE'});await load();}catch(e){Toast.error(errorText(e));}}}>撤销判定</Button>}]} records={distinct} empty="暂无独立设备判定"/>}
      {section==='merges'&&<RecordsTable title="已合并设备" columns={[{title:'来源设备',dataIndex:'source_name',render:(v,r)=>v||r.source_id},{title:'目标设备',dataIndex:'target_name',render:(v,r)=>v||r.target_id},{title:'时间',dataIndex:'created_at',render:humanTime},{title:'操作',render:(_,r)=><Button size="small" type="tertiary" onClick={()=>confirmDanger({title:'撤销设备合并',content:`确定撤销“${r.source_name||r.source_id}”与“${r.target_name||r.target_id}”的合并吗？来源设备及其历史将重新分离。`,okText:'撤销合并',cancelText:'取消',onOk:async()=>{try{await api(`/api/admin/identity/merges/${r.id}/undo`,{method:'POST'});await Promise.all([load(),refresh()]);Toast.success('已撤销设备合并');}catch(e){Toast.error(errorText(e));throw e;}}})}>撤销合并</Button>}]} records={merges} empty="暂无合并记录"/>}
    </Card>
  </>;
}

function TelemetryView({ samples, range, setRange }) {
  const latest = samples.at(-1)?.payload;
  const rangeOptions=[{value:'recent',label:'近 1 小时'},{value:'hours6',label:'近 6 小时'},{value:'retained',label:'已保留数据'}];
  const gpuRows=(latest?.gpus||[]).map((gpu,index)=>({id:index,name:gpu.name||`显卡 ${index+1}`,usage:formatPercent(gpu.usage_percent),temperature:gpu.temperature_celsius==null?'—':`${gpu.temperature_celsius} °C`}));
  const diskRows=(latest?.disks||[]).map((disk,index)=>({id:index,mount:disk.mount||`磁盘 ${index+1}`,usage:formatPercent(disk.usage_percent),free:formatBytes(disk.free_bytes),total:formatBytes(disk.total_bytes)}));
  const batteryState=({charging:'充电中',discharging:'放电中',idle:'未充放电'})[latest?.battery?.state]||'未检测到';
  const summary = latest ? [
    { name: 'CPU 使用率', value: formatPercent(latest.cpu?.usage_percent), hint: `${latest.cpu?.logical_cores || '—'} 个逻辑核心` },
    { name: '内存使用率', value: formatPercent(latest.memory?.usage_percent), hint: `${formatBytes(latest.memory?.used_bytes)} / ${formatBytes(latest.memory?.total_bytes)}` },
    { name: '当前网络', value: latest.wifi?.ssid || '有线或未识别', hint: latest.wifi?.signal_percent == null ? '网络详情请查看硬件配置' : `Wi‑Fi 信号 ${latest.wifi.signal_percent}%` },
    { name: '电源状态', value: latest.battery?.charge_percent == null ? batteryState : formatPercent(latest.battery.charge_percent), hint: latest.battery?.charge_percent == null ? '台式机通常不提供电池数据' : batteryState },
  ] : [];
  const points=(field)=>thinPoints(samples.map((row)=>({time:row.received_at,value:field(row.payload)})).filter((v)=>v.value!=null));
  return <><div className="card-toolbar telemetry-toolbar"><div><Title heading={5}>实时状态</Title><Text type="tertiary">最近一次采集的资源状态；历史范围仅影响下方趋势和明细。</Text></div><Select value={range} onChange={setRange} optionList={rangeOptions}/></div>{latest ? <div className="telemetry-summary">{summary.map((row) => <Card className="telemetry-stat" key={row.name} bordered><Text type="tertiary">{row.name}</Text><Title heading={3}>{row.value}</Title><Text type="tertiary" size="small">{row.hint}</Text></Card>)}</div> : <Empty title="暂无实时状态" description="设备上报遥测后会在这里显示。" />}<LineChart title="CPU 与内存使用率" series={[{name:'CPU',color:'#6bbcff',values:points((p)=>p.cpu?.usage_percent)},{name:'内存',color:'#a78bfa',values:points((p)=>p.memory?.usage_percent)}]} unit="%" max={100} empty="当前范围暂无使用率历史" /><div className="hardware-two-col"><RecordsTable title={`显卡状态 · ${gpuRows.length} 块`} columns={[{title:'显卡',dataIndex:'name'},{title:'使用率',dataIndex:'usage'},{title:'温度',dataIndex:'temperature'}]} records={gpuRows} empty="暂无显卡实时数据"/><RecordsTable title={`磁盘空间 · ${diskRows.length} 个分区`} columns={[{title:'分区',dataIndex:'mount'},{title:'已用',dataIndex:'usage'},{title:'剩余空间',dataIndex:'free'},{title:'总容量',dataIndex:'total'}]} records={diskRows} empty="暂无磁盘实时数据"/></div></>;
}
function formatBytes(value) {
  if (value == null || !Number.isFinite(Number(value)) || Number(value) < 0) return '—';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let amount = Number(value);
  let unitIndex = 0;
  while (amount >= 1024 && unitIndex < units.length - 1) {
    amount /= 1024;
    unitIndex += 1;
  }
  return `${amount.toFixed(unitIndex ? 1 : 0)} ${units[unitIndex]}`;
}
function NetworkView({ data, period, setPeriod, loading = false }) {
  const options = [{ value: 'point', label: '点' }, { value: 'day', label: '天' }, { value: 'week', label: '周' }, { value: 'month', label: '月' }];
  const ticks = data?.ticks || [];
  const pings = data?.pings || [];
  const targets = ['server', 'gateway', 'internet'];
  // 服务端以 NULL 表示无法估算该采样间隔的流量。保留空值，不能误画成 0 流量。
  const traffic = (data?.samples || []).map((sample) => ({
    time: sample.observed_at,
    receive: Number.isFinite(Number(sample.received_bytes)) && Number(sample.received_bytes) >= 0 ? Number(sample.received_bytes) : null,
    send: Number.isFinite(Number(sample.sent_bytes)) && Number(sample.sent_bytes) >= 0 ? Number(sample.sent_bytes) : null,
  }));
  const wifi = data?.wifi || [];
  const pingLines = targets.map((target) => ({ name: ({ server: '服务器', gateway: '默认网关', internet: 'news.qq.com' })[target], values: thinPoints(pings.filter((item) => item.target === target).map((item) => ({ time: item.observed_at, value: item.success ? 100 : 0 }))), color: ({ server: '#6bbcff', gateway: '#51d0a3', internet: '#ffb86b' })[target] }));
  const latencyLines = targets.map((target) => ({ name: ({ server: '服务器', gateway: '默认网关', internet: 'news.qq.com' })[target], values: thinPoints(pings.filter((item) => item.target === target && item.success && item.latency_ms != null).map((item) => ({ time: item.observed_at, value: item.latency_ms }))), color: ({ server: '#6bbcff', gateway: '#51d0a3', internet: '#ffb86b' })[target] }));
  const wifiRateLines = [{ name:'接收',color:'#6bbcff',values:thinPoints(wifi.filter((v)=>v.receive_mbps!=null).map((v)=>({time:v.observed_at,value:v.receive_mbps}))) },{name:'发送',color:'#ffb86b',values:thinPoints(wifi.filter((v)=>v.transmit_mbps!=null).map((v)=>({time:v.observed_at,value:v.transmit_mbps}))) }];
  const trafficLines = [
    { name: '下载', color: '#6bbcff', values: thinPoints(traffic.map((item) => ({ time: item.time, value: item.receive == null ? null : item.receive / (1024 * 1024) }))) },
    { name: '上传', color: '#a78bfa', values: thinPoints(traffic.map((item) => ({ time: item.time, value: item.send == null ? null : item.send / (1024 * 1024) }))) },
  ];
  // Both arrays are ascending; walk them once instead of rescanning and reparsing
  // every sample for every tick (which freezes the UI for week/month ranges).
  const sampleTimes=(data?.samples||[]).map((sample)=>Date.parse(sample.observed_at)).filter(Number.isFinite);
  let sampleCursor=0;
  const onlinePoints=ticks.map((time)=>{
    const tick=Date.parse(time);
    while(sampleCursor<sampleTimes.length&&sampleTimes[sampleCursor]<tick-120000)sampleCursor++;
    return {time,value:sampleCursor<sampleTimes.length&&sampleTimes[sampleCursor]<=tick+120000?100:0};
  });
  const totalReceived = traffic.reduce((sum, item) => sum + (item.receive ?? 0), 0);
  const totalSent = traffic.reduce((sum, item) => sum + (item.send ?? 0), 0);
  const incompleteTrafficIntervals = traffic.filter((item) => item.receive == null || item.send == null).length;
  const currentWifi = wifi.at(-1);
  const trafficHint = incompleteTrafficIntervals ? `含 ${incompleteTrafficIntervals} 个未采集区间，未计入累计流量` : '全部采样区间均已统计';
  return <><div className="card-toolbar"><div><Title heading={5}>历史网络统计</Title><Text type="tertiary">{data?.started_at ? `开始采集 ${humanTime(data.started_at)}` : '暂无起始采样'} · 图表按选择的时间范围汇总</Text></div><RadioGroup className="period-segment" type="button" size="small" aria-label="网络统计时间范围" value={period} onChange={(event)=>setPeriod(event?.target?.value ?? event)} options={options} /></div>
    <Spin spinning={loading}>
    <div className="network-summary-grid"><Stat label="在线率" value={data?.total_ticks ? `${(data.online_ticks * 100 / data.total_ticks).toFixed(1)}%` : '—'} /><Stat label="已统计下载流量" value={formatBytes(totalReceived)} tone="blue" /><Stat label="已统计上传流量" value={formatBytes(totalSent)} tone="green" /><Stat label="当前无线网络" value={currentWifi?.ssid || '未连接'} tone="orange" /></div>
    <LineChart title="设备在线率" points={thinPoints(onlinePoints)} unit="%" color="#51d0a3" max={100} empty="当前时段没有在线监测记录" />
    <LineChart title="采样区间流量" series={trafficLines} unit=" MB" empty="当前时段暂无网络流量采样" />
    <Text type="tertiary" size="small">流量按客户端上报速率与实际采样间隔估算；{trafficHint}。</Text>
    <LineChart title="Wi-Fi 信号强度" points={thinPoints(wifi.filter((v) => v.signal_percent != null).map((v) => ({ time: v.observed_at, value: v.signal_percent })))} unit="%" color="#51d0a3" max={100} empty="当前时段暂无 Wi-Fi 历史数据" />
    <LineChart title="Wi-Fi 链路速率" series={wifiRateLines} unit=" Mbps" empty="当前时段暂无 Wi-Fi 速率数据" />
    <LineChart title="客户端 Ping 连通率" series={pingLines} unit="%" max={100} empty="当前时段暂无 Ping 数据" />
    <LineChart title="客户端 Ping 延迟" series={latencyLines} unit=" ms" empty="当前时段暂无 Ping 延迟数据" />
    </Spin>
  </>;
}
function thinPoints(points, limit=280) { if(points.length<=limit)return points; const stride=Math.ceil(points.length/limit); const reduced=points.filter((_,i)=>i%stride===0); if(reduced.at(-1)!==points.at(-1))reduced.push(points.at(-1)); return reduced; }
function LineChart({ title, points = [], series, unit = '', color = '#6bbcff', max, empty }) {
  const list = series?.length ? series : [{ name: title, values: points, color }];
  const merged = list.flatMap((item) => item.values || []).filter((v) => Number.isFinite(Number(v.value)));
  if (!merged.length) return <Card className="inner-card chart-card" bordered><Title heading={5}>{title}</Title><Empty title={empty || '暂无数据'} /></Card>;
  const cap = max || Math.max(1, ...merged.map((v) => Number(v.value)));
  const w = 800; const h = 212; const pad = 28; const plotBottom = h - pad - 20; const plotHeight = plotBottom - pad;
  // 时间轴取第一条序列的首/中/末采样；用合并后的数组会让标签重复或错序。
  const axisValues = (list[0]?.values || []).filter((point) => point?.time);
  const chartTimes = axisValues.length ? [axisValues[0].time, axisValues[Math.floor((axisValues.length - 1) / 2)].time, axisValues.at(-1).time] : [];
  const sampleCount = Math.max(...list.map((line) => (line.values || []).length));
  const chartTime = (value) => value ? new Intl.DateTimeFormat('zh-CN', { month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' }).format(new Date(value)) : '';
  const metrics = list.map((line) => { const values=(line.values||[]).map((point)=>Number(point.value)).filter(Number.isFinite); return { ...line, latest:values.at(-1), min:Math.min(...values), max:Math.max(...values) }; });
  return <Card className="inner-card chart-card" bordered><div className="chart-heading"><div><Title heading={5}>{title}</Title><Text type="tertiary" size="small">最新 {metrics.map((line)=>`${line.name} ${line.latest.toFixed(1)}${unit}`).join(' · ')}</Text></div><Space wrap>{metrics.map((line) => <span className="chart-legend" key={line.name}><i style={{ background: line.color }} />{line.name} {line.min.toFixed(1)}–{line.max.toFixed(1)}{unit}</span>)}</Space></div>
    <svg className="line-chart" viewBox={`0 0 ${w} ${h}`} role="img" aria-label={title}>
      <defs>{metrics.map((line,index)=><linearGradient id={`chart-fill-${index}`} key={line.name} x1="0" x2="0" y1="0" y2="1"><stop offset="0" stopColor={line.color} stopOpacity=".28"/><stop offset="1" stopColor={line.color} stopOpacity="0"/></linearGradient>)}</defs>
      {[0, .25, .5, .75, 1].map((t) => <g key={t}><line x1={pad} x2={w - pad} y1={pad + plotHeight * t} y2={pad + plotHeight * t} /><text x="0" y={pad + plotHeight * t + 4}>{`${Math.round(cap * (1 - t))}${unit}`}</text></g>)}
      {list.map((line, index) => {
        const values = line.values || [];
        const pointAt = (point, valueIndex) => ({
          x: pad + (w - pad * 2) * (values.length < 2 ? .5 : valueIndex / (values.length - 1)),
          y: plotBottom - plotHeight * Math.max(0, Math.min(1, Number(point.value) / cap)),
          point,
          valueIndex,
        });
        const segments = [];
        let segment = [];
        values.forEach((point, valueIndex) => {
          if (Number.isFinite(Number(point.value))) segment.push(pointAt(point, valueIndex));
          else if (segment.length) { segments.push(segment); segment = []; }
        });
        if (segment.length) segments.push(segment);
        return <g key={line.name}>{segments.map((items, segmentIndex) => {
          const coords = items.map(({ x, y }) => `${x},${y}`).join(' ');
          const area = `${items[0].x},${plotBottom} ${coords} ${items.at(-1).x},${plotBottom}`;
          return <g key={segmentIndex}><polygon points={area} fill={`url(#chart-fill-${index})`} /><polyline points={coords} fill="none" stroke={line.color} strokeWidth="3" strokeLinejoin="round" strokeLinecap="round" /></g>;
        })}{values.length <= 48 && segments.flat().map(({ x, y, point, valueIndex }) => <circle key={`${point.time}-${valueIndex}`} cx={x} cy={y} r="3.5" fill={line.color}><title>{`${humanTime(point.time)} · ${point.value}${unit}`}</title></circle>)}</g>;
      })}
      {chartTimes.map((time, index) => <text className="axis-time" key={`${time}-${index}`} x={[pad, w / 2, w - pad][index]} y={h - 2} textAnchor={index === 0 ? 'start' : index === 2 ? 'end' : 'middle'}>{chartTime(time)}</text>)}
    </svg><Text type="tertiary" size="small">采样 {sampleCount} 次 · 缺失数据保留为空档</Text>
  </Card>;
}

function Stat({ label, value, icon, tone = 'blue' }) {
  return <Card className={`stat-card ${tone}`} bordered>
    <div className="stat-icon" aria-hidden="true">{icon}</div>
    <Text type="tertiary" component="span" className="stat-label">{label}</Text>
    <Title heading={3} className="stat-value">{value}</Title>
  </Card>;
}

function RecordsPage({ api, onRefresh, onOpenDevice, title, description, records, empty }) {
  // 过滤条件放在页面内，切换告警/事件时不会沿用上一次的选择。
  const [kindFilter, setKindFilter] = useState('all');
  const filtered = records.filter((row) => kindFilter === 'all' || String(row.kind || '').includes(kindFilter));
  const columns = [
    { title: '类型', dataIndex: 'kind', render: (value) => <Tag color={statusTone(value)}>{eventName(value)}</Tag> },
    { title: '设备', dataIndex: 'name', render: (value) => <b>{value || '—'}</b> },
    { title: '说明', dataIndex: 'message', render: (value, row) => value || row.description || ALERT_HINTS[row.kind] || '—' },
    { title: '时间', dataIndex: 'occurred_at', render: (value, row) => humanTime(value || row.updated_at) },
    { title: '操作', render: (_, row) => <Space>
      {title === '当前告警' && <Button size="small" onClick={async (event) => { event.stopPropagation?.(); try { await api(`/api/admin/alerts/${encodeURIComponent(row.client_id)}/${encodeURIComponent(row.kind)}/ack`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ note: '' }) }); Toast.success('告警已确认'); await onRefresh(); } catch (error) { Toast.error(errorText(error)); } }}>确认</Button>}
      {onOpenDevice && <Button size="small" theme="borderless" disabled={!row.client_id} onClick={() => onOpenDevice(row.client_id)}>查看设备</Button>}
    </Space> },
  ];
  return <><div className="page-heading"><div><Text className="overline">MONITORING</Text><Title heading={2}>{title}</Title><Text type="tertiary">{description}</Text></div></div>
    <Card className="data-card" bordered><div className="card-toolbar"><Title heading={5}>{title} <Text type="tertiary">{records.length}</Text></Title><Select value={kindFilter} onChange={setKindFilter} optionList={[{ label: '全部类型', value: 'all' }, { label: 'offline', value: 'offline' }, { label: 'disk', value: 'disk' }, { label: 'ping', value: 'ping' }, { label: 'online', value: 'online' }]} /></div>
      <Table columns={columns} dataSource={filtered} rowKey={(row, index) => `${row.client_id || ''}-${row.kind || ''}-${row.occurred_at || row.updated_at || index}`} pagination={tablePagination(20)} empty={<Empty title={empty} />} />
    </Card></>;
}

createRoot(document.getElementById('root')).render(<AppErrorBoundary><App /></AppErrorBoundary>);
