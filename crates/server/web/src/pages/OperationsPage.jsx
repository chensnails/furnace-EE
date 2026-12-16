import React, { useState } from 'react';
import { Tabs, Tag, Typography } from 'antd';
import PageHeader from '../components/PageHeader';
import { ErrorState } from '../components/StateViews';
import { useResource } from '../hooks/useResource';
import TasksTab from './operations/TasksTab';
import GroupsTagsTab from './operations/GroupsTagsTab';
import SoftwareTab from './operations/SoftwareTab';
import SettingsTab from './operations/SettingsTab';
import AuditTab from './operations/AuditTab';

const { Text } = Typography;

const TABS = [
  ['tasks', '批量任务'], ['groups', '分组与标签'], ['software', '软件基线'], ['settings', '策略设置'], ['audit', '操作审计'],
];

export default function OperationsPage({ api, devices }) {
  const [tab, setTab] = useState('tasks');
  // 健康分在页头常驻，只拉取轻量摘要；各标签页的数据由各自组件按需加载。
  const summary = useResource((signal) => api('/api/admin/operations/summary', { signal }), [api]);

  return (
    <>
      <PageHeader
        overline="OPERATIONS"
        title="运维工作台"
        description="批量执行 agnet 任务，维护分组、标签、软件基线和服务策略。"
        extra={<Tag color="blue">健康分 {summary.data?.health_score ?? '—'}</Tag>}
      />
      {summary.error && <ErrorState title="运维摘要加载失败" message={summary.error} onRetry={summary.reload} />}
      <Tabs className="ops-tabs" type="line" size="small" activeKey={tab} onChange={setTab} items={TABS.map(([key, label]) => ({ key, label }))} />
      {tab === 'tasks' && <TasksTab api={api} devices={devices} />}
      {tab === 'groups' && <GroupsTagsTab api={api} devices={devices} />}
      {tab === 'software' && <SoftwareTab api={api} />}
      {tab === 'settings' && <SettingsTab api={api} />}
      {tab === 'audit' && <AuditTab api={api} devices={devices} />}
    </>
  );
}
