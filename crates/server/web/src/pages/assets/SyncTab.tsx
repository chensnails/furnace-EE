import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Select, Skeleton, Space, Table, Tag, Typography } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import { errorText, isAbortError } from '../../lib/api';
import { humanTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import { WEEKDAY_OPTIONS, type SyncRun, type SyncSettings } from './types';

const HOUR_OPTIONS = Array.from({ length: 24 }, (_, index) => ({ value: String(index), label: `${String(index).padStart(2, '0')} 时` }));
const MINUTE_OPTIONS = Array.from({ length: 60 }, (_, index) => ({ value: String(index), label: `${String(index).padStart(2, '0')} 分` }));
const DEFAULT_SETTINGS: SyncSettings = { frequency: 'daily', hour: '8', minute: '0', weekday: 'mon' };

const V1_ENDPOINTS = [
  '/it-assets/dashboard',
  '/it-assets/stats',
  '/it-assets/filters',
  '/it-assets/assets?page=1&page_size=20&q=关键字&presence=present',
  '/it-assets/assets/{epandian_id}',
];

function runStatus(status?: string) {
  if (status === 'success') return <Tag color="green">成功</Tag>;
  if (status === 'running') return <Tag color="blue">进行中</Tag>;
  if (status === 'failed') return <Tag color="red">失败</Tag>;
  return <Tag>{status || '—'}</Tag>;
}

export default function SyncTab({ api, onSynced }: { api: any; onSynced?: () => void }) {
  const [settings, setSettings] = useState<SyncSettings>(DEFAULT_SETTINGS);
  const [schedule, setSchedule] = useState('');
  const [nextRunAt, setNextRunAt] = useState('');
  const [lastSync, setLastSync] = useState<SyncRun | null>(null);
  const [configured, setConfigured] = useState(false);
  const [runs, setRuns] = useState<SyncRun[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [saving, setSaving] = useState(false);
  const [syncing, setSyncing] = useState(false);

  const load = useCallback(async (signal?: AbortSignal) => {
    try {
      const options = signal ? { signal } : undefined;
      const [settingsData, runsData] = await Promise.all([
        api('/api/admin/it-assets/sync-settings', options),
        api('/api/admin/it-assets/sync-runs?limit=20', options),
      ]);
      const next = settingsData?.settings || {};
      setSettings({
        frequency: next.frequency === 'weekly' ? 'weekly' : 'daily',
        weekday: WEEKDAY_OPTIONS.some((item) => item.value === next.weekday) ? next.weekday : 'mon',
        hour: String(next.hour ?? '8'),
        minute: String(next.minute ?? '0'),
      });
      setSchedule(settingsData?.schedule || '');
      setNextRunAt(settingsData?.next_run_at || '');
      setLastSync(settingsData?.last_sync || null);
      setConfigured(Boolean(settingsData?.configured));
      setRuns(Array.isArray(runsData) ? runsData : []);
      setError('');
      return true;
    } catch (reason) {
      if (!isAbortError(reason)) setError(errorText(reason));
      return false;
    } finally {
      setLoading(false);
    }
  }, [api]);

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  async function save() {
    setSaving(true);
    try {
      const result = await api('/api/admin/it-assets/sync-settings', {
        method: 'PUT',
        json: {
          frequency: settings.frequency,
          weekday: settings.weekday,
          hour: Number(settings.hour),
          minute: Number(settings.minute),
        },
      });
      if (result?.settings) {
        setSettings({
          frequency: result.settings.frequency === 'weekly' ? 'weekly' : 'daily',
          weekday: result.settings.weekday || 'mon',
          hour: String(result.settings.hour ?? '8'),
          minute: String(result.settings.minute ?? '0'),
        });
      }
      setSchedule(result?.schedule || '');
      setNextRunAt(result?.next_run_at || '');
      Toast.success({ content: '同步计划已保存' });
      await load();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSaving(false);
    }
  }

  async function syncNow() {
    setSyncing(true);
    try {
      const result = await api('/api/admin/it-assets/sync', { method: 'POST' });
      Toast.success({ content: `资产同步完成：读取 ${result?.fetched ?? 0} 项，保留 ${result?.kept ?? 0} 项` });
      await load();
      onSynced?.();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
      await load();
    } finally {
      setSyncing(false);
    }
  }

  if (loading && !schedule && !error) return <Card className="inner-card"><Skeleton active paragraph={{ rows: 6 }} /></Card>;

  return (
    <Space orientation="vertical" size="small" style={{ width: '100%' }}>
      {error && (
        <Alert
          type="error"
          showIcon
          title="无法读取资产同步设置"
          description={error}
          action={<Button size="small" onClick={() => void load()}>重试</Button>}
        />
      )}
      <Card
        className="inner-card"
        title="同步计划"
        extra={
          <Space wrap>
            <Button icon={<ReloadOutlined />} onClick={() => void load()} loading={loading}>刷新</Button>
            <Button type="primary" loading={syncing} disabled={!configured} onClick={() => void syncNow()}>立即同步</Button>
          </Space>
        }
      >
        {!configured && (
          <Alert
            style={{ marginBottom: 10 }}
            type="warning"
            showIcon
            title="尚未配置易盘点凭据"
            description="请在服务端配置文件或环境变量设置 FURNACE_EPANDIAN_APP_ID 与 FURNACE_EPANDIAN_APP_SECRET（可选 FURNACE_IT_ROOT_CATEGORY_CODE，默认 C0100；FURNACE_PERSON_LOOKUP_URL 为人员查询地址），重启服务端后即可同步。"
          />
        )}
        <div className="asset-sync-form">
          <label className="field-stack" style={{ margin: 0 }}>
            <span>同步频率</span>
            <Select
              aria-label="同步频率"
              value={settings.frequency}
              onChange={(value) => setSettings((current) => ({ ...current, frequency: value }))}
              options={[{ value: 'daily', label: '每天' }, { value: 'weekly', label: '每周' }]}
            />
          </label>
          <label className="field-stack" style={{ margin: 0 }}>
            <span>星期（每周模式）</span>
            <Select
              aria-label="同步星期"
              value={settings.weekday}
              disabled={settings.frequency !== 'weekly'}
              onChange={(value) => setSettings((current) => ({ ...current, weekday: value }))}
              options={WEEKDAY_OPTIONS}
            />
          </label>
          <label className="field-stack" style={{ margin: 0 }}>
            <span>小时</span>
            <Select
              aria-label="同步小时"
              value={settings.hour}
              onChange={(value) => setSettings((current) => ({ ...current, hour: value }))}
              options={HOUR_OPTIONS}
            />
          </label>
          <label className="field-stack" style={{ margin: 0 }}>
            <span>分钟</span>
            <Select
              aria-label="同步分钟"
              value={settings.minute}
              onChange={(value) => setSettings((current) => ({ ...current, minute: value }))}
              options={MINUTE_OPTIONS}
            />
          </label>
        </div>
        <Space wrap style={{ marginTop: 10 }}>
          <Button type="primary" loading={saving} onClick={() => void save()}>保存计划</Button>
          <Typography.Text type="secondary">当前计划：{schedule || '—'}</Typography.Text>
          <Typography.Text type="secondary">下次执行：{humanTime(nextRunAt)}</Typography.Text>
          <Typography.Text type="secondary">
            最近任务：{lastSync ? <>{runStatus(lastSync.status)} {humanTime(lastSync.finished_at || lastSync.started_at)}</> : '暂无'}
          </Typography.Text>
        </Space>
        {lastSync?.status === 'failed' && lastSync.error && (
          <Alert style={{ marginTop: 10 }} type="error" showIcon title="最近同步失败" description={lastSync.error} />
        )}
      </Card>
      <Card className="inner-card" title="同步记录">
        <Table
          rowKey="id"
          size="small"
          loading={loading}
          pagination={false}
          dataSource={runs}
          scroll={{ x: 760 }}
          locale={{ emptyText: '暂无同步记录' }}
          columns={[
            { title: '批次', dataIndex: 'id', width: 70 },
            { title: '状态', dataIndex: 'status', width: 90, render: (value: string) => runStatus(value) },
            { title: '开始时间', dataIndex: 'started_at', width: 170, render: (value: string) => humanTime(value) },
            { title: '结束时间', dataIndex: 'finished_at', width: 170, render: (value: string) => humanTime(value) },
            { title: '读取', dataIndex: 'fetched', width: 70, render: (value: number) => value ?? 0 },
            { title: '保留', dataIndex: 'kept', width: 70, render: (value: number) => value ?? 0 },
            { title: '说明', dataIndex: 'error', render: (value: string) => value || '—' },
          ]}
        />
      </Card>
      <Card className="inner-card" title="接口说明">
        <Typography.Paragraph>
          基础路径：<Typography.Text code>{`${window.location.origin}/api/v1`}</Typography.Text>。请求头：<Typography.Text code>Authorization: Bearer &lt;API令牌&gt;</Typography.Text>。令牌在 <a href="#/api">接口与令牌</a> 页面创建，撤销立即生效。
        </Typography.Paragraph>
        <Table
          size="small"
          rowKey="path"
          pagination={false}
          dataSource={V1_ENDPOINTS.map((path) => ({ path }))}
          columns={[
            { title: '方法', width: 80, render: () => <Tag color="green">GET</Tag> },
            { title: '路径', dataIndex: 'path', render: (value: string) => <Typography.Text code>{value}</Typography.Text> },
          ]}
        />
        <Typography.Paragraph type="secondary" style={{ marginTop: 8 }}>
          资产数据仅在最近成功同步批次内对外提供；管理端部件资产核对仍使用 /api/admin/assets/components。
        </Typography.Paragraph>
      </Card>
    </Space>
  );
}
