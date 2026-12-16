import React, { useMemo, useState } from 'react';
import {
  CloudOutlined as IconCloud, DesktopOutlined as IconDesktop, FilterOutlined as IconFilter,
  HistoryOutlined as IconHistory, SearchOutlined as IconSearch, StarFilled as IconStar,
  StarOutlined as IconStarStroked, WarningOutlined as IconAlertTriangle,
} from '@ant-design/icons';
import { Button, Card, Drawer, Input, Select, Space, Tag, Typography } from 'antd';
import DataTable from '../components/DataTable';
import Empty from '../components/Empty';
import SectionTitle from '../components/SectionTitle';
import PageHeader from '../components/PageHeader';
import { Stat } from '../components/Stat';
import { filterDevices, isOnline, sortDevices } from '../lib/device';
import { humanTime } from '../lib/format';
import { tablePagination } from '../lib/constants';
import { readableTextColor } from '../lib/colors';
import { useFavorites } from '../hooks/useFavorites';
import { useMediaQuery } from '../hooks/useMediaQuery';
import DeviceDetail from './DeviceDetail';

const { Text } = Typography;

const DEFAULTS = { query: '', status: 'all', groupFilter: 'all', tagFilter: 'all', osFilter: 'all', changeFilter: 'all', sort: 'recent' };
const FILTER_KEYS = ['query', 'status', 'groupFilter', 'tagFilter', 'osFilter', 'changeFilter', 'sort'];
const STATUS_LABELS = { online: '在线', offline: '离线' };
const CHANGE_LABELS = { changed: '有部件更换', unchanged: '无部件更换' };
const SORT_LABELS = { recent: '最近上报', name: '名称', online: '在线优先', snapshots: '快照数', cpu: 'CPU 使用率', memory: '内存使用率', favorite: '收藏优先' };

function MembershipTags({ device }) {
  return (
    <span className="device-memberships">
      {(device.groups || []).map((group) => (
        <Tag key={`g-${group.id}`} size="small" style={{ background: group.color, color: readableTextColor(group.color) }}>组 · {group.name}</Tag>
      ))}
      {(device.tags || []).map((tag) => (
        <Tag key={`t-${tag.id}`} size="small" style={{ background: tag.color, color: readableTextColor(tag.color) }}>{tag.name}</Tag>
      ))}
    </span>
  );
}

export default function DevicesPage({
  api, onRefresh, devices, total, online, alerts, groups, tags, filters, onFilterChange, onClearFilters, onResetAdvanced,
  searching, selected, setSelected, current, details, detailTab, onDetailTabChange, snapshotMatches,
}) {
  const isMobile = useMediaQuery('(max-width: 768px)');
  const [moreOpen, setMoreOpen] = useState(false);
  const { favorites, toggleFavorite } = useFavorites();

  const osOptions = useMemo(() => [...new Set(devices.map((item) => item.os_name).filter(Boolean))].sort(), [devices]);
  const visible = useMemo(() => {
    const filtered = filterDevices(devices, { ...filters, snapshotMatches });
    return sortDevices(filtered, filters.sort, favorites);
  }, [devices, filters, favorites, snapshotMatches]);

  const activeChips = FILTER_KEYS.filter((key) => filters[key] !== DEFAULTS[key]).map((key) => {
    let label = filters[key];
    if (key === 'query') label = `搜索：${filters[key]}`;
    else if (key === 'status') label = `状态：${STATUS_LABELS[filters[key]] || filters[key]}`;
    else if (key === 'groupFilter') label = `分组：${groups.find((item) => String(item.id) === filters[key])?.name || filters[key]}`;
    else if (key === 'tagFilter') label = `标签：${tags.find((item) => String(item.id) === filters[key])?.name || filters[key]}`;
    else if (key === 'osFilter') label = `系统：${filters[key]}`;
    else if (key === 'changeFilter') label = `变更：${CHANGE_LABELS[filters[key]] || filters[key]}`;
    else if (key === 'sort') label = `排序：${SORT_LABELS[filters[key]] || filters[key]}`;
    return { key, label };
  });
  const advancedCount = ['groupFilter', 'tagFilter', 'osFilter', 'changeFilter'].filter((key) => filters[key] !== DEFAULTS[key]).length;

  const columns = useMemo(() => [
    {
      title: '设备',
      dataIndex: 'hostname',
      render: (_, row) => (
        <div className="device-row">
          <button className="device-cell" onClick={(event) => { event.stopPropagation(); setSelected(row.client_id); }}>
            <span className={`state-dot ${isOnline(row) ? 'online' : ''}`} />
            <span>
              <b>{row.note || row.hostname || '未命名设备'}</b>
              <small>{row.manufacturer} {row.model}</small>
            </span>
          </button>
          <MembershipTags device={row} />
          <Button
            className="device-favorite"
            type="text"
            size="small"
            aria-label={favorites.has(row.client_id) ? '取消收藏' : '收藏'}
            title={favorites.has(row.client_id) ? '取消收藏' : '收藏'}
            icon={favorites.has(row.client_id) ? <IconStar /> : <IconStarStroked />}
            onClick={(event) => { event.stopPropagation?.(); toggleFavorite(row.client_id); }}
          />
        </div>
      ),
    },
    { title: '系统', dataIndex: 'os_name', render: (value) => value || '—' },
    { title: '客户端', dataIndex: 'app_version', render: (value, row) => <Space><Tag color={row.client_kind === 'probe' ? 'blue' : 'grey'}>{row.client_kind === 'probe' ? 'agnet' : '桌面端'}</Tag><span>{value || '—'}</span></Space> },
    { title: 'CPU / 内存', render: (_, row) => `${row.cpu_percent == null ? '—' : `${row.cpu_percent.toFixed(1)}%`} / ${row.memory_percent == null ? '—' : `${row.memory_percent.toFixed(1)}%`}` },
    { title: '最近上报', dataIndex: 'last_seen', render: humanTime },
    { title: '状态', render: (_, row) => <Tag color={isOnline(row) ? 'green' : 'grey'}>{isOnline(row) ? '在线' : '离线'}</Tag> },
  ], [favorites, setSelected, toggleFavorite]);

  const resetKey = JSON.stringify(filters);
  const advancedSelects = (
    <>
      <div className="field-stack">
        <label htmlFor="filter-group">分组</label>
        <Select id="filter-group" className="full-select" value={filters.groupFilter} onChange={(value) => onFilterChange('groupFilter', value)} options={[{ label: '全部分组', value: 'all' }, ...groups.map((item) => ({ label: item.name, value: String(item.id) }))]} />
      </div>
      <div className="field-stack">
        <label htmlFor="filter-tag">标签</label>
        <Select id="filter-tag" className="full-select" value={filters.tagFilter} onChange={(value) => onFilterChange('tagFilter', value)} options={[{ label: '全部标签', value: 'all' }, ...tags.map((item) => ({ label: item.name, value: String(item.id) }))]} />
      </div>
      <div className="field-stack">
        <label htmlFor="filter-os">操作系统</label>
        <Select id="filter-os" className="full-select" value={filters.osFilter} onChange={(value) => onFilterChange('osFilter', value)} options={[{ label: '全部系统', value: 'all' }, ...osOptions.map((value) => ({ label: value, value }))]} />
      </div>
      <div className="field-stack">
        <label htmlFor="filter-change">部件变更</label>
        <Select id="filter-change" className="full-select" value={filters.changeFilter} onChange={(value) => onFilterChange('changeFilter', value)} options={[{ label: '全部变更', value: 'all' }, { label: '有部件更换', value: 'changed' }, { label: '无部件更换', value: 'unchanged' }]} />
      </div>
    </>
  );

  return (
    <>
      <PageHeader overline="ENDPOINTS" title="设备中心" description="设备健康状态、客户端版本和近期上报情况。" />
      <div className="stat-grid">
        <Stat label="设备总数" value={total} icon={<IconDesktop />} />
        <Stat label="当前在线" value={online} tone="green" icon={<IconCloud />} />
        <Stat label="当前告警" value={alerts} tone={alerts ? 'orange' : 'blue'} icon={<IconAlertTriangle />} />
        <Stat label="在线率" value={total ? `${Math.round(online * 100 / total)}%` : '—'} icon={<IconHistory />} />
      </div>
      <Card className="data-card">
        <div className="card-toolbar">
          <div>
            <SectionTitle>终端列表</SectionTitle>
            <Text type="secondary">共 {total} 台 · 当前显示 {visible.length} 台</Text>
          </div>
          <Space wrap className="filter-toolbar">
            <Input prefix={<IconSearch />} value={filters.query} onChange={(event) => onFilterChange('query', event.target.value)} placeholder="搜索设备、软件、序列号或编号" allowClear aria-label="搜索设备" />
            <Select value={filters.status} onChange={(value) => onFilterChange('status', value)} aria-label="按状态筛选" options={[{ label: '全部状态', value: 'all' }, { label: '在线', value: 'online' }, { label: '离线', value: 'offline' }]} />
            <Select value={filters.sort} onChange={(value) => onFilterChange('sort', value)} aria-label="排序方式" options={Object.entries(SORT_LABELS).map(([value, label]) => ({ label, value }))} />
            <Button icon={<IconFilter />} onClick={() => setMoreOpen(true)}>更多筛选{advancedCount ? ` · ${advancedCount}` : ''}</Button>
            {activeChips.length > 0 && <Button onClick={onClearFilters}>清空筛选</Button>}
          </Space>
        </div>
        {activeChips.length > 0 && (
          <div className="filter-chips" aria-label="已选筛选条件">
            {activeChips.map((chip) => (
              <Tag key={chip.key} closable onClose={(event) => { event.preventDefault(); onFilterChange(chip.key, DEFAULTS[chip.key]); }}>{chip.label}</Tag>
            ))}
          </div>
        )}
        {filters.query && <Text type="secondary" size="small" className="search-hint">{searching ? '正在搜索历史快照中的软件和序列号…' : '搜索包含当前设备字段及全部历史快照里的程序名称、部件名称和序列号'}</Text>}
        {isMobile ? (
          visible.length ? (
            <div className="device-card-list">
              {visible.map((row) => (
                <Card
                  key={row.client_id}
                  className={`device-mobile-card${selected === row.client_id ? ' selected-row' : ''}`}
                  size="small"
                  role="button"
                  tabIndex={0}
                  aria-label={`查看设备 ${row.note || row.hostname || row.client_id} 详情`}
                  onClick={() => setSelected(row.client_id)}
                  onKeyDown={(event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); setSelected(row.client_id); } }}
                >
                  <div className="device-mobile-head">
                    <span className={`state-dot ${isOnline(row) ? 'online' : ''}`} />
                    <b>{row.note || row.hostname || '未命名设备'}</b>
                    <Tag color={isOnline(row) ? 'green' : 'grey'}>{isOnline(row) ? '在线' : '离线'}</Tag>
                    <Button
                      className="device-favorite"
                      type="text"
                      size="small"
                      aria-label={favorites.has(row.client_id) ? '取消收藏' : '收藏'}
                      icon={favorites.has(row.client_id) ? <IconStar /> : <IconStarStroked />}
                      onClick={(event) => { event.stopPropagation?.(); toggleFavorite(row.client_id); }}
                    />
                  </div>
                  <div className="device-mobile-meta">
                    <span>{row.os_name || '未知系统'}</span>
                    <span>{row.client_kind === 'probe' ? 'agnet' : '桌面端'} {row.app_version || ''}</span>
                    <span>CPU {row.cpu_percent == null ? '—' : `${row.cpu_percent.toFixed(1)}%`} · 内存 {row.memory_percent == null ? '—' : `${row.memory_percent.toFixed(1)}%`}</span>
                    <span>最近上报 {humanTime(row.last_seen)}</span>
                  </div>
                  <MembershipTags device={row} />
                </Card>
              ))}
            </div>
          ) : <Empty title="没有匹配设备" description="调整搜索内容或筛选条件后重试。" />
        ) : (
          <DataTable
            className="devices-table"
            columns={columns}
            dataSource={visible}
            rowKey="client_id"
            pagination={tablePagination(20, resetKey)}
            onRow={(row) => ({
              onClick: () => setSelected(row.client_id),
              onKeyDown: (event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); setSelected(row.client_id); } },
              tabIndex: 0,
              'aria-current': selected === row.client_id ? 'true' : undefined,
              className: selected === row.client_id ? 'selected-row' : '',
            })}
            empty={<Empty title="没有匹配设备" description="调整搜索内容或筛选条件后重试。" />}
          />
        )}
      </Card>
      <Drawer title="更多筛选" placement="right" size="min(360px, 100vw)" open={moreOpen} onClose={() => setMoreOpen(false)}>
        {advancedSelects}
        <Space className="drawer-actions">
          <Button onClick={onResetAdvanced}>重置高级筛选</Button>
          <Button type="primary" onClick={() => setMoreOpen(false)}>查看 {visible.length} 台设备</Button>
        </Space>
      </Drawer>
      <Drawer
        open={Boolean(current)}
        onClose={() => setSelected('')}
        size="min(1120px, calc(100vw - 24px))"
        className="device-side-sheet"
        destroyOnHidden
        title={current && (
          <div className="side-sheet-title">
            <span className={`state-dot ${isOnline(current) ? 'online' : ''}`} />
            <div>
              <b>{current.note || current.hostname || '未命名设备'}</b>
              <small>{[current.manufacturer, current.model].filter(Boolean).join(' ') || '设备信息待采集'}</small>
            </div>
            <Tag color={isOnline(current) ? 'green' : 'grey'}>{isOnline(current) ? '在线' : '离线'}</Tag>
          </div>
        )}
      >
        {current && <DeviceDetail api={api} onRefresh={onRefresh} onDeleted={() => setSelected('')} current={current} details={details} tab={detailTab || 'telemetry'} onTabChange={onDetailTabChange} />}
      </Drawer>
    </>
  );
}
