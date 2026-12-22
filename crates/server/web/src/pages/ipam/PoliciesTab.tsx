import { useEffect, useState } from 'react';
import { Alert, Button, Card, Checkbox, InputNumber, Modal, Progress, Select, Space, Switch, Tag, Typography } from 'antd';
import { PlusOutlined } from '@ant-design/icons';
import DataTable from '../../components/DataTable';
import { errorText } from '../../lib/api';
import { humanTime, formatPercent } from '../../lib/format';
import { Toast } from '../../lib/toast';
import type { IpamNetwork, IpamSchedule, IpamThreshold } from './types';
import { usagePercent } from './types';

const { Text } = Typography;

interface PoliciesTabProps {
  api: (path: string, options?: any) => Promise<any>;
  networks: IpamNetwork[];
  thresholds: IpamThreshold[];
  schedules: IpamSchedule[];
  onChanged: () => void;
}

export default function PoliciesTab({ api, networks, thresholds, schedules, onChanged }: PoliciesTabProps) {
  const [drafts, setDrafts] = useState<Record<number, number | null>>({});
  const [savingKey, setSavingKey] = useState<string | null>(null);
  const [scheduleModal, setScheduleModal] = useState<{ mode: 'create' | 'edit'; networkId?: number } | null>(null);
  const [scheduleForm, setScheduleForm] = useState<any>({ network_id: undefined, enabled: true, interval_minutes: 60, max_hosts: 256 });

  useEffect(() => {
    const next: Record<number, number | null> = {};
    for (const item of thresholds) next[item.network_id] = item.threshold;
    setDrafts(next);
  }, [thresholds]);

  async function saveThreshold(item: IpamThreshold) {
    const value = Number(drafts[item.network_id]);
    if (!Number.isFinite(value) || value < 1 || value > 100) { Toast.warning({ content: '阈值必须在 1 到 100 之间' }); return; }
    setSavingKey(`threshold-${item.network_id}`);
    try {
      await api('/api/admin/ipam/thresholds', { method: 'POST', json: { network_id: item.network_id, threshold: Math.round(value) } });
      Toast.success({ content: `已将 ${item.cidr} 的容量阈值设为 ${Math.round(value)}%` });
      onChanged();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSavingKey(null);
    }
  }

  function openCreateSchedule() {
    const unscheduled = networks.find((network) => !schedules.some((item) => item.network_id === network.id));
    if (!unscheduled) { Toast.info({ content: '所有网段都已配置定时探测计划' }); return; }
    setScheduleForm({ network_id: unscheduled.id, enabled: true, interval_minutes: 60, max_hosts: 256 });
    setScheduleModal({ mode: 'create' });
  }
  function openEditSchedule(row: IpamSchedule) {
    setScheduleForm({
      network_id: row.network_id,
      enabled: Boolean(row.enabled),
      interval_minutes: row.interval_minutes,
      max_hosts: row.max_hosts,
    });
    setScheduleModal({ mode: 'edit', networkId: row.network_id });
  }
  async function saveSchedule() {
    if (!scheduleForm.network_id) { Toast.warning({ content: '请选择网段' }); return; }
    const interval = Math.round(Number(scheduleForm.interval_minutes));
    const maxHosts = Math.round(Number(scheduleForm.max_hosts));
    if (!Number.isFinite(interval) || interval < 5 || interval > 10080) { Toast.warning({ content: '探测间隔必须在 5 到 10080 分钟之间' }); return; }
    if (!Number.isFinite(maxHosts) || maxHosts < 1 || maxHosts > 1024) { Toast.warning({ content: '最大主机数必须在 1 到 1024 之间' }); return; }
    setSavingKey('schedule-save');
    try {
      await api('/api/admin/ipam/scan/schedules', {
        method: 'POST',
        json: {
          network_id: Number(scheduleForm.network_id),
          enabled: Boolean(scheduleForm.enabled),
          interval_minutes: interval,
          max_hosts: maxHosts,
        },
      });
      Toast.success({ content: '定时探测计划已保存' });
      setScheduleModal(null);
      onChanged();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSavingKey(null);
    }
  }
  async function toggleSchedule(row: IpamSchedule, checked: boolean) {
    setSavingKey(`schedule-${row.network_id}`);
    try {
      await api('/api/admin/ipam/scan/schedules', {
        method: 'POST',
        json: {
          network_id: row.network_id,
          enabled: checked,
          interval_minutes: row.interval_minutes,
          max_hosts: row.max_hosts,
        },
      });
      Toast.success({ content: checked ? `已启用 ${row.cidr} 定时探测` : `已停用 ${row.cidr} 定时探测` });
      onChanged();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSavingKey(null);
    }
  }
  function removeSchedule(row: IpamSchedule) {
    Modal.confirm({
      title: `删除定时探测计划 · ${row.cidr}`,
      content: '删除后该网段不再自动探测；已经开始的探测任务不受影响。',
      okText: '删除',
      okButtonProps: { danger: true },
      cancelText: '取消',
      onOk: async () => {
        try {
          await api(`/api/admin/ipam/scan/schedules/${row.network_id}`, { method: 'DELETE' });
          Toast.success({ content: '定时探测计划已删除' });
          onChanged();
        } catch (reason) {
          Toast.error({ content: errorText(reason) });
        }
      },
    });
  }

  const thresholdColumns = [
    {
      title: '网段',
      width: 230,
      render: (_: unknown, row: IpamThreshold) => (
        <div>
          <b>{row.cidr}</b>
          {row.name && <div><Text type="secondary">{row.name}</Text></div>}
        </div>
      ),
    },
    {
      title: '使用情况',
      width: 130,
      render: (_: unknown, row: IpamThreshold) => {
        const network = networks.find((item) => item.id === row.network_id);
        return `${network?.used ?? 0} / ${network?.total ?? 0}`;
      },
    },
    {
      title: '当前使用率',
      width: 190,
      render: (_: unknown, row: IpamThreshold) => {
        const network = networks.find((item) => item.id === row.network_id);
        const percent = usagePercent(network?.used ?? 0, network?.total ?? 0);
        return (
          <div className="ipam-usage">
            <Progress percent={percent} size="small" showInfo={false} />
            <span>{formatPercent(percent)}</span>
          </div>
        );
      },
    },
    {
      title: '告警阈值（%）',
      width: 150,
      render: (_: unknown, row: IpamThreshold) => (
        <InputNumber
          aria-label={`${row.cidr} 容量阈值`}
          min={1}
          max={100}
          value={drafts[row.network_id] ?? row.threshold}
          onChange={(value) => setDrafts((prev) => ({ ...prev, [row.network_id]: value as number | null }))}
          style={{ width: 110 }}
        />
      ),
    },
    {
      title: '状态',
      width: 110,
      render: (_: unknown, row: IpamThreshold) => {
        const network = networks.find((item) => item.id === row.network_id);
        const percent = usagePercent(network?.used ?? 0, network?.total ?? 0);
        const threshold = Number(drafts[row.network_id] ?? row.threshold);
        return percent >= threshold ? <Tag color="orange">达到阈值</Tag> : <Tag color="green">正常</Tag>;
      },
    },
    {
      title: '操作',
      width: 90,
      render: (_: unknown, row: IpamThreshold) => (
        <Button size="small" type="primary" loading={savingKey === `threshold-${row.network_id}`} onClick={() => void saveThreshold(row)}>保存</Button>
      ),
    },
  ];

  const scheduleColumns = [
    {
      title: '网段',
      width: 200,
      render: (_: unknown, row: IpamSchedule) => {
        const network = networks.find((item) => item.id === row.network_id);
        return (
          <div>
            <b>{row.cidr || network?.cidr || `#${row.network_id}`}</b>
            {network?.name && <div><Text type="secondary">{network.name}</Text></div>}
          </div>
        );
      },
    },
    {
      title: '启用',
      dataIndex: 'enabled',
      width: 90,
      render: (value: boolean, row: IpamSchedule) => (
        <Switch
          checked={Boolean(value)}
          loading={savingKey === `schedule-${row.network_id}`}
          aria-label={`${row.cidr} 定时探测`}
          onChange={(checked) => void toggleSchedule(row, checked)}
        />
      ),
    },
    { title: '间隔', dataIndex: 'interval_minutes', width: 130, render: (value: number) => `每 ${value} 分钟` },
    { title: '最大主机数', dataIndex: 'max_hosts', width: 110 },
    { title: '上次运行', dataIndex: 'last_run_at', width: 165, render: humanTime },
    { title: '下次运行', dataIndex: 'next_run_at', width: 165, render: (value: number) => humanTime(value ? value * 1000 : null) },
    {
      title: '操作',
      width: 150,
      render: (_: unknown, row: IpamSchedule) => (
        <Space size={4} wrap>
          <Button size="small" onClick={() => openEditSchedule(row)}>编辑</Button>
          <Button size="small" danger onClick={() => removeSchedule(row)}>删除</Button>
        </Space>
      ),
    },
  ];

  const creatableNetworks = networks.filter((network) => !schedules.some((item) => item.network_id === network.id));

  return (
    <>
      <Alert
        style={{ marginBottom: 8 }}
        type="info"
        showIcon
        title="策略说明"
        description="容量阈值用于总览告警；定时探测由服务端每 30 秒检查一次到期计划，同一网段已有探测任务进行时跳过本轮。"
      />
      <Card className="inner-card" title="容量阈值">
        <DataTable
          columns={thresholdColumns}
          dataSource={thresholds}
          rowKey="network_id"
          pagination={false}
          scroll={{ x: 900 }}
          empty="暂无网段"
        />
      </Card>
      <Card
        className="inner-card"
        title="定时探测计划"
        extra={
          <Space wrap size={8}>
            {savingKey === 'schedule-save' && <Text type="secondary">保存中…</Text>}
            <Button size="small" type="primary" icon={<PlusOutlined />} disabled={!creatableNetworks.length} onClick={openCreateSchedule}>新增计划</Button>
          </Space>
        }
      >
        <DataTable
          columns={scheduleColumns}
          dataSource={schedules}
          rowKey="network_id"
          pagination={false}
          scroll={{ x: 980 }}
          empty="尚未配置定时探测计划"
        />
      </Card>
      <Modal
        title={scheduleModal?.mode === 'edit' ? '编辑定时探测计划' : '新增定时探测计划'}
        open={!!scheduleModal}
        onCancel={() => setScheduleModal(null)}
        onOk={() => void saveSchedule()}
        okText="保存"
        cancelText="取消"
        confirmLoading={savingKey === 'schedule-save'}
        width="min(520px, calc(100vw - 32px))"
        destroyOnHidden
      >
        <div className="ipam-form-grid">
          <div className="field-stack ipam-span-2">
            <label htmlFor="ipam-schedule-network">网段</label>
            <Select
              id="ipam-schedule-network"
              className="full-select"
              disabled={scheduleModal?.mode === 'edit'}
              value={scheduleForm.network_id}
              onChange={(value) => setScheduleForm((prev: any) => ({ ...prev, network_id: value }))}
              options={(scheduleModal?.mode === 'edit' ? networks : creatableNetworks).map((item) => ({
                value: item.id,
                label: `${item.cidr}${item.name ? ` · ${item.name}` : ''}`,
              }))}
              placeholder="选择网段"
            />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-schedule-interval">探测间隔（分钟）<span>5–10080</span></label>
            <InputNumber
              id="ipam-schedule-interval"
              min={5}
              max={10080}
              value={scheduleForm.interval_minutes}
              onChange={(value) => setScheduleForm((prev: any) => ({ ...prev, interval_minutes: value }))}
              style={{ width: '100%' }}
            />
          </div>
          <div className="field-stack">
            <label htmlFor="ipam-schedule-hosts">最大主机数 <span>1–1024</span></label>
            <InputNumber
              id="ipam-schedule-hosts"
              min={1}
              max={1024}
              value={scheduleForm.max_hosts}
              onChange={(value) => setScheduleForm((prev: any) => ({ ...prev, max_hosts: value }))}
              style={{ width: '100%' }}
            />
          </div>
          <div className="field-stack ipam-span-2">
            <Checkbox checked={scheduleForm.enabled} onChange={(event) => setScheduleForm((prev: any) => ({ ...prev, enabled: event.target.checked }))}>
              启用该定时探测计划
            </Checkbox>
            <Text type="secondary">每次触发按地址顺序探测前 N 个主机；在线且原状态为“可用”的地址会自动变为“已分配”。</Text>
          </div>
        </div>
      </Modal>
    </>
  );
}
