import { useCallback, useState } from 'react';
import { Button, Tabs } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import PageHeader from '../components/PageHeader';
import ComponentsTab from './assets/ComponentsTab';
import DashboardTab from './assets/DashboardTab';
import QueryTab from './assets/QueryTab';
import SyncTab from './assets/SyncTab';

type TabKey = 'dashboard' | 'query' | 'components' | 'sync';
const TAB_KEYS: TabKey[] = ['dashboard', 'query', 'components', 'sync'];

function initialTab(params: Record<string, string>): TabKey {
  if (params?.client_id) return 'components';
  const requested = params?.tab as TabKey;
  return TAB_KEYS.includes(requested) ? requested : 'dashboard';
}

/**
 * 资产系统（原独立 epandian-assets 系统并入 furnace）：
 * 一个入口内提供资产大屏、资产查询、部件关联与同步设置，数据与鉴权复用本服务。
 */
export default function AssetsPage({ api, devices, onOpenDevice, params = {} }: any) {
  const [tab, setTab] = useState<TabKey>(() => initialTab(params));
  const [focusClientId, setFocusClientId] = useState(() => String(params?.client_id || ''));
  const [version, setVersion] = useState(0);

  const refreshAll = useCallback(() => setVersion((value) => value + 1), []);

  function changeTab(next: TabKey) {
    setTab(next);
    const hash = next === 'dashboard' ? '#/assets' : `#/assets?tab=${next}`;
    try { window.history.replaceState(null, '', hash); } catch { /* 忽略不可用历史记录环境 */ }
  }

  function clearFocus() {
    setFocusClientId('');
    try { window.history.replaceState(null, '', '#/assets?tab=components'); } catch { /* 忽略不可用历史记录环境 */ }
  }

  return (
    <>
      <PageHeader
        overline="ASSET MANAGEMENT SYSTEM"
        title="资产系统"
        description="易盘点 IT 资产台账：资产大屏、多条件查询、部件关联与同步计划；数据存放于本服务数据库，沿用管理端登录鉴权。"
        extra={<Button icon={<ReloadOutlined />} onClick={refreshAll}>刷新</Button>}
      />
      <Tabs
        className="ipam-tabs asset-tabs"
        activeKey={tab}
        onChange={(key) => changeTab(key as TabKey)}
        items={[
          { key: 'dashboard', label: '资产大屏', children: <DashboardTab api={api} version={version} /> },
          { key: 'query', label: '资产查询', children: <QueryTab api={api} version={version} /> },
          {
            key: 'components',
            label: '部件关联',
            children: (
              <ComponentsTab
                api={api}
                devices={devices}
                onOpenDevice={onOpenDevice}
                focusClientId={focusClientId}
                onClearFocus={clearFocus}
                version={version}
              />
            ),
          },
          { key: 'sync', label: '同步设置', children: <SyncTab api={api} onSynced={refreshAll} /> },
        ]}
      />
    </>
  );
}
