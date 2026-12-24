import { useEffect, useState } from 'react';
import { Alert, Button, Card, Select, Space, Typography } from 'antd';
import { ReloadOutlined } from '@ant-design/icons';
import { LineChart } from '../../components/LineChart';
import { errorText, isAbortError } from '../../lib/api';
import { toMbps, type NmsInterface, type NmsMetricsResponse } from '../../lib/nms';

const { Text } = Typography;

const RANGE_OPTIONS = [
  { value: '1h', label: '近 1 小时' },
  { value: '24h', label: '近 24 小时' },
  { value: '7d', label: '近 7 天' },
];

function bucketLabel(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return '原始采样';
  if (seconds % 3600 === 0) return `${seconds / 3600} 小时`;
  if (seconds % 60 === 0) return `${seconds / 60} 分钟`;
  return `${seconds} 秒`;
}

interface MetricsPanelProps {
  api: any;
  deviceId: number;
  version: number;
}

/** 指标趋势：端口流量/错包 + 设备 CPU/内存/温度，支持 1h/24h/7d 与单端口下钻。 */
export default function MetricsPanel({ api, deviceId, version }: MetricsPanelProps) {
  const [range, setRange] = useState('24h');
  const [ifIndex, setIfIndex] = useState(0);
  const [interfaces, setInterfaces] = useState<NmsInterface[]>([]);
  const [metrics, setMetrics] = useState<NmsMetricsResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [tick, setTick] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    api(`/api/admin/nms/devices/${deviceId}/interfaces`, { signal: controller.signal })
      .then((data) => {
        const list: NmsInterface[] = Array.isArray(data?.items) ? data.items.filter((item: any) => item.is_physical) : [];
        setInterfaces(list);
        setIfIndex((current) => current && !list.some((item) => item.if_index === current) ? 0 : current);
      })
      .catch(() => { /* 端口下拉读取失败不影响趋势图，错误由指标请求提示 */ });
    return () => controller.abort();
  }, [api, deviceId, version]);

  useEffect(() => {
    const controller = new AbortController();
    const query = new URLSearchParams();
    query.set('range', range);
    if (ifIndex > 0) query.set('if_index', String(ifIndex));
    setLoading(true);
    api(`/api/admin/nms/devices/${deviceId}/metrics?${query}`, { signal: controller.signal })
      .then((data) => {
        setMetrics(data || null);
        setError('');
      })
      .catch((reason) => {
        if (!isAbortError(reason)) setError(errorText(reason));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [api, deviceId, version, tick, range, ifIndex]);

  const interfaceSeries = Array.isArray(metrics?.interface_series) ? metrics.interface_series : [];
  const deviceSeries = Array.isArray(metrics?.device_series) ? metrics.device_series : [];
  const selectedPort = interfaces.find((item) => item.if_index === ifIndex);
  const portLabel = ifIndex > 0 ? (selectedPort?.if_name || `端口 #${ifIndex}`) : '全部物理端口（合计）';

  const trafficSeries = [
    { name: '入向', color: '#6bbcff', values: interfaceSeries.map((row) => ({ time: row.at, value: toMbps(row.in_bps) })) },
    { name: '出向', color: '#a78bfa', values: interfaceSeries.map((row) => ({ time: row.at, value: toMbps(row.out_bps) })) },
  ];
  const errorSeries = [
    { name: '入向错包', color: '#ffb86b', values: interfaceSeries.map((row) => ({ time: row.at, value: row.in_errors })) },
    { name: '出向错包', color: '#ff7a9c', values: interfaceSeries.map((row) => ({ time: row.at, value: row.out_errors })) },
  ];
  const usageSeries = [
    { name: 'CPU', color: '#6bbcff', values: deviceSeries.map((row) => ({ time: row.at, value: row.cpu_percent })) },
    { name: '内存', color: '#a78bfa', values: deviceSeries.map((row) => ({ time: row.at, value: row.mem_percent })) },
  ];
  const temperatureSeries = [
    { name: '温度', color: '#51d0a3', values: deviceSeries.map((row) => ({ time: row.at, value: row.temperature_c })) },
  ];

  return (
    <Card className="inner-card">
      <div className="nms-toolbar">
        <Space wrap size={8}>
          <Select value={range} options={RANGE_OPTIONS} onChange={setRange} aria-label="指标时间范围" />
          <Select
            value={ifIndex}
            onChange={setIfIndex}
            style={{ minWidth: 220 }}
            options={[
              { value: 0, label: '全部物理端口（合计）' },
              ...interfaces.map((item) => ({ value: item.if_index, label: `${item.if_name || `#${item.if_index}`}（ifIndex ${item.if_index}）` })),
            ]}
            aria-label="选择端口"
          />
        </Space>
        <Space wrap size={8}>
          {metrics && <Text type="secondary">聚合粒度 {bucketLabel(Number(metrics.bucket_seconds || 0))} / 点</Text>}
          <Button icon={<ReloadOutlined />} loading={loading} onClick={() => setTick((value) => value + 1)}>刷新指标</Button>
        </Space>
      </div>
      {error && (
        <Alert
          style={{ marginBottom: 8 }}
          type="error"
          showIcon
          title="无法读取指标趋势"
          description={error}
          action={<Button size="small" onClick={() => setTick((value) => value + 1)}>重试</Button>}
        />
      )}
      <LineChart
        title={`端口流量 · ${portLabel}`}
        series={trafficSeries}
        unit=" Mbps"
        empty="暂无端口流量采样；完成至少两次成功轮询后才会出现速率曲线"
      />
      <LineChart
        title={`端口错包 · ${portLabel}`}
        series={errorSeries}
        unit=" 个"
        empty="暂无错包采样；错包统计为每个轮询间隔的增量"
      />
      <LineChart
        title="CPU 与内存使用率"
        series={usageSeries}
        unit="%"
        max={100}
        empty="暂无 CPU / 内存采样；部分设备需支持厂商私有 MIB 才会上报"
      />
      <LineChart
        title="设备温度"
        series={temperatureSeries}
        unit=" °C"
        empty="暂无温度采样；设备未提供温度传感器或 MIB 不支持"
      />
      <Text type="secondary">
        端口流量按物理端口求和后取桶内平均；切换单端口可查看其入向/出向速率与错包增量。指标保留 30 天（可由服务端环境变量调整）。
      </Text>
    </Card>
  );
}
