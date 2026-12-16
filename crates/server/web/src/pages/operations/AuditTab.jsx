import React from 'react';
import { RecordsTable } from '../../components/RecordsTable';
import { ErrorState } from '../../components/StateViews';
import { auditLabel, TASK_KINDS, taskKindLabel } from '../../lib/constants';
import { humanTime } from '../../lib/format';
import { useResource } from '../../hooks/useResource';

export default function AuditTab({ api, devices }) {
  const resource = useResource((signal) => api('/api/admin/audit', { signal }), [api]);
  const entries = resource.data?.entries || [];
  // 审计记录只存编号或枚举值，展示时翻译成设备名/任务类型，避免出现裸 UUID。
  const auditDetail = (value) => {
    if (!value) return '—';
    const device = devices.find((item) => item.client_id === value);
    if (device) return device.note || device.hostname || value;
    return TASK_KINDS[value] ? taskKindLabel(value) : value;
  };
  return (
    <>
      {resource.error && <ErrorState message={resource.error} onRetry={resource.reload} />}
      <RecordsTable
        title="管理审计"
        columns={[
          { title: '时间', dataIndex: 'created_at', render: humanTime },
          { title: '操作', dataIndex: 'action', render: (value) => auditLabel(value) },
          { title: '对象', dataIndex: 'subject', render: (value) => /^\d+$/.test(value || '') ? `#${value}` : (value || '—') },
          { title: '详情', dataIndex: 'detail', render: auditDetail },
        ]}
        records={entries}
        empty="暂无审计记录"
      />
    </>
  );
}
