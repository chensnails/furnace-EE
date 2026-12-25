import { useCallback, useEffect, useState } from 'react';
import { Alert, Button, Card, Segmented, Space, Tag, Typography } from 'antd';
import { ReloadOutlined, SyncOutlined } from '@ant-design/icons';
import PageHeader from '../components/PageHeader';
import DataTable from '../components/DataTable';
import { errorText, isAbortError } from '../lib/api';
import { humanTime } from '../lib/format';
import {
  LINK_ANOMALY_LABEL,
  LINK_ANOMALY_STATUS_META,
  anomalySubjectHref,
  linkAnomalyText,
} from '../lib/linkage';
import { Toast } from '../lib/toast';

const STATUS_OPTIONS = [
  { value: 'open', label: '待处理' },
  { value: 'ignored', label: '已忽略' },
  { value: 'resolved', label: '已恢复' },
  { value: 'all', label: '全部' },
];

const EMPTY_TEXT: Record<string, string> = {
  open: '当前没有待处理的联动异常',
  ignored: '没有已忽略的联动异常',
  resolved: '没有已恢复的联动异常',
  all: '暂无联动异常记录',
};

function subjectTypeLabel(value?: string): string {
  if (value === 'device') return '设备';
  if (value === 'asset') return '资产';
  if (value === 'address') return 'IP 地址';
  return value || '对象';
}

/** 联动异常全局列表：统一查看设备 / 资产 / 地址关联异常，支持忽略噪声与恢复检查。 */
export default function LinkagePage({ api }: { api: any }) {
  const [status, setStatus] = useState('open');
  const [items, setItems] = useState<any[]>([]);
  const [total, setTotal] = useState(0);
  const [truncated, setTruncated] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState('');

  const load = useCallback(async (signal?: AbortSignal) => {
    setLoading(true);
    try {
      const result = await api(`/api/admin/linkage/anomalies?status=${status}&limit=500`, signal ? { signal } : undefined);
      if (!signal?.aborted) {
        const rows = Array.isArray(result?.items) ? result.items : [];
        setItems(rows);
        setTotal(Number.isFinite(Number(result?.total)) ? Number(result.total) : rows.length);
        setTruncated(Boolean(result?.truncated));
        setError('');
      }
    } catch (reason) {
      if (!isAbortError(reason)) setError(errorText(reason));
    } finally {
      if (!signal?.aborted) setLoading(false);
    }
  }, [api, status]);

  useEffect(() => {
    const controller = new AbortController();
    void load(controller.signal);
    return () => controller.abort();
  }, [load]);

  async function run(key: string, task: () => Promise<any>, message: string) {
    setBusy(key);
    try {
      await task();
      Toast.success({ content: message });
      await load();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setBusy('');
    }
  }

  function setAnomalyStatus(id: number, next: 'ignore' | 'reopen') {
    return run(`status:${id}:${next}`, () => api(`/api/admin/linkage/anomalies/${id}/${next}`, {
      method: 'POST',
      json: {},
    }), next === 'ignore' ? '已忽略该联动异常' : '已恢复检查该异常');
  }

  function reconcile() {
    return run('reconcile', () => api('/api/admin/linkage/reconcile', { method: 'POST', json: {} }), '联动对账已完成');
  }

  const columns: any[] = [
    {
      title: '异常类型',
      width: 210,
      render: (_: unknown, row: any) => (
        <Space size={4} wrap>
          <Tag color={row.severity === 'warning' ? 'orange' : 'blue'}>{LINK_ANOMALY_LABEL[row.kind] || row.kind}</Tag>
          <Typography.Text type="secondary" className="linkage-code">{row.kind}</Typography.Text>
        </Space>
      ),
    },
    {
      title: '关联对象',
      width: 190,
      render: (_: unknown, row: any) => (
        <div className="asset-link-cell">
          <a href={anomalySubjectHref(row)}>{row.subject_name || row.subject_id}</a>
          <span className="asset-link-state">{subjectTypeLabel(row.subject_type)} · {row.subject_id}</span>
        </div>
      ),
    },
    {
      title: '异常说明',
      render: (_: unknown, row: any) => linkAnomalyText(row) || '—',
    },
    {
      title: '状态',
      width: 90,
      render: (_: unknown, row: any) => {
        const meta = LINK_ANOMALY_STATUS_META[row.status] || { label: row.status || '未知', color: 'default' };
        return <Tag color={meta.color}>{meta.label}</Tag>;
      },
    },
    { title: '首次发现', dataIndex: 'first_seen', width: 160, render: humanTime },
    { title: '最近发现', dataIndex: 'last_seen', width: 160, render: humanTime },
    {
      title: '操作',
      width: 180,
      render: (_: unknown, row: any) => (
        <Space size={4} wrap>
          {row.status === 'open' && (
            <Button size="small" loading={busy === `status:${row.id}:ignore`} disabled={Boolean(busy)} onClick={() => void setAnomalyStatus(row.id, 'ignore')}>忽略</Button>
          )}
          {row.status === 'ignored' && (
            <Button size="small" loading={busy === `status:${row.id}:reopen`} disabled={Boolean(busy)} onClick={() => void setAnomalyStatus(row.id, 'reopen')}>恢复检查</Button>
          )}
          <a href={anomalySubjectHref(row)}>查看对象</a>
        </Space>
      ),
    },
  ];

  return (
    <>
      <PageHeader
        overline="CROSS-SYSTEM LINKAGE"
        title="联动异常"
        description="统一管理设备、资产与 IP 地址之间的对账异常。虚拟网卡（Hyper-V/WSL、VMware、VirtualBox、VPN 隧道等）地址不参与 IP 冲突判定；已确认无需处理的异常可忽略并保留记录。"
        extra={(
          <Space wrap>
            <Button icon={<SyncOutlined />} loading={busy === 'reconcile'} onClick={() => void reconcile()}>重新对账</Button>
            <Button icon={<ReloadOutlined />} loading={loading} onClick={() => void load()}>刷新</Button>
          </Space>
        )}
      />
      <Card className="inner-card" size="small">
        <div className="linkage-toolbar" style={{ marginBottom: 10 }}>
          <Segmented value={status} onChange={(value) => setStatus(String(value))} options={STATUS_OPTIONS} />
          <Typography.Text type="secondary">
            共 {total} 条{truncated ? `（仅显示前 ${items.length} 条）` : ''}
          </Typography.Text>
        </div>
        {error && (
          <Alert
            style={{ marginBottom: 10 }}
            type="error"
            showIcon
            title="无法读取联动异常"
            description={error}
            action={<Button size="small" onClick={() => void load()}>重试</Button>}
          />
        )}
        <DataTable
          rowKey="id"
          columns={columns}
          dataSource={items}
          loading={loading}
          scroll={{ x: 1120 }}
          pagination={{ pageSize: 20, showSizeChanger: true, pageSizeOpts: ['10', '20', '50'], stateKey: `linkage-anomalies:${status}` }}
          empty={EMPTY_TEXT[status] || '暂无联动异常记录'}
        />
      </Card>
    </>
  );
}
