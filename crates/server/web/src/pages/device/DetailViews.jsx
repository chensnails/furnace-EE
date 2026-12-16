import React from 'react';
import { Button, Card, Collapse, Descriptions, Radio, Select, Space, Spin, Tag, Typography } from 'antd';
import { DesktopOutlined, HistoryOutlined, ReloadOutlined } from '@ant-design/icons';
import Empty from '../../components/Empty';
import SectionTitle from '../../components/SectionTitle';
import { RecordsTable } from '../../components/RecordsTable';
import { InfoCard, SectionHeading } from '../../components/InfoCard';
import { Stat } from '../../components/Stat';
import { LineChart } from '../../components/LineChart';
import { formatBytes, formatPercent, humanTime, thinPoints } from '../../lib/format';
import { isOnline } from '../../lib/device';

const { Text } = Typography;

export function OverviewView({ current, snapshots, agnetStatus, telemetry, onAcceptSuggestion }) {
  const suggestion = current.asset_match_state === 'suggested' && current.asset_suggestion_code;
  const identity = [
    ['设备名称', current.note || current.hostname || '未命名设备'],
    ['主机名', current.hostname || '—'],
    ['设备类型', current.client_kind === 'probe' ? 'agnet 后台节点' : '桌面客户端'],
    ['厂商 / 型号', [current.manufacturer, current.model].filter(Boolean).join(' ') || '—'],
    ['操作系统', current.os_name || '—'],
    ['使用人', current.user_name || '—'],
    ['资产编码', current.asset_code || '—'],
    ['资产匹配', current.asset_match_state === 'matched' ? '序列号已匹配' : current.asset_match_state === 'confirmed_suggestion' ? '智能匹配已确认' : current.asset_match_state === 'ambiguous' ? '存在多个精确匹配，待确认' : suggestion ? '发现智能候选，待确认' : current.asset_match_state === 'unmatched' ? '未匹配到资产' : current.asset_match_state === 'no_serial' ? '未采集到可匹配序列号' : '未同步'],
    ...(suggestion ? [['智能候选', <Space size="small" wrap><Tag color="orange">{current.asset_suggestion_code}</Tag><Text type="secondary">{current.asset_suggestion_user || '未登记使用人'} · 相似度 {current.asset_suggestion_score}% · 序列号 {current.asset_suggestion_serial}</Text><Button size="small" type="primary" onClick={onAcceptSuggestion}>确认关联</Button></Space>, 3]] : []),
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
    ['电池', telemetry.battery?.charge_percent == null ? '未检测到' : `${formatPercent(telemetry.battery.charge_percent)} · ${telemetry.battery.state || '—'}`],
  ] : [];
  return (
    <>
      <SectionHeading title="设备概况" description="身份、连接状态与采集覆盖，一屏内完成核对" />
      <InfoCard title="设备身份" description="用于识别终端与核对资产归属" items={identity} column={3} layout="vertical" bordered className="overview-card" />
      <InfoCard title="运行状态" description="最近连接、客户端和采集状态" items={runtime} column={3} layout="vertical" bordered className="overview-card" />
      {telemetry && <InfoCard title="最近遥测" description="最后一次采集到的资源状态" items={telemetryItems} column={3} layout="vertical" bordered className="overview-card" />}
    </>
  );
}

export function HardwareView({ hardware }) {
  if (!hardware) return <Card className="inner-card"><Empty title="暂无硬件快照" description="等待设备完成一次硬件信息采集。" /></Card>;
  const cpu = hardware.cpu || {};
  const memory = hardware.memory || {};
  const board = hardware.motherboard || {};
  const os = hardware.os || {};
  const overview = [
    ['整机', [hardware.computer?.manufacturer, hardware.computer?.model].filter(Boolean).join(' ') || '—'],
    ['处理器', cpu.name || '—'],
    ['内存', memory.total_bytes ? formatBytes(memory.total_bytes) : '—'],
    ['主板', [board.manufacturer, board.product].filter(Boolean).join(' ') || '—'],
    ['操作系统', os.name || '—'],
    ['采集耗时', hardware.elapsed_ms ? `${hardware.elapsed_ms} ms` : '—'],
  ];
  const diskRows = (hardware.disks || []).map((disk, index) => ({
    id: index,
    name: disk.model || `磁盘 ${index + 1}`,
    kind: [disk.media, disk.bus].filter(Boolean).join(' · ') || '—',
    capacity: disk.size_bytes ? formatBytes(disk.size_bytes) : '—',
    health: disk.health || '未知',
    partitions: (disk.partitions || []).map((p) => `${p.letter} ${formatBytes(p.total_bytes - p.free_bytes)} / ${formatBytes(p.total_bytes)}`).join(' · ') || '—',
  }));
  const memoryRows = (memory.modules || []).map((item, index) => ({
    id: index,
    slot: item.slot || `插槽 ${index + 1}`,
    spec: [item.kind, item.capacity_bytes && formatBytes(item.capacity_bytes), item.configured_mts && `${item.configured_mts} MT/s`].filter(Boolean).join(' · ') || '—',
    vendor: item.manufacturer || '—',
  }));
  const gpuRows = (hardware.gpus || []).map((gpu, index) => ({ id: index, name: gpu.name || `显卡 ${index + 1}`, vendor: gpu.vendor || '—', vram: gpu.vram_bytes ? formatBytes(gpu.vram_bytes) : '—', driver: gpu.driver_version || '—' }));
  const networkRows = (hardware.network || []).map((item, index) => ({
    id: index,
    name: item.name || `网卡 ${index + 1}`,
    state: item.connected ? '已连接' : '未连接',
    speed: item.speed_mbps ? `${item.speed_mbps} Mbps` : '—',
    mac: item.mac_address || '—',
    address: item.ip_addresses?.join(' · ') || '—',
    wifi: item.wifi?.ssid || '—',
    wireless: item.wifi ? [`信号 ${item.wifi.signal_percent ?? '—'}%`, `信道 ${item.wifi.channel ?? '—'}`, `${item.wifi.rx_mbps ?? '—'} / ${item.wifi.tx_mbps ?? '—'} Mbps`].join(' · ') : '—',
  }));
  const displayRows = (hardware.displays || []).map((item, index) => ({
    id: index,
    name: item.name || `显示器 ${index + 1}`,
    primary: item.primary,
    manufacturer: item.manufacturer || '—',
    serial: item.serial || '—',
    made: item.manufactured || '—',
    panel: [item.diagonal_inch && `${item.diagonal_inch} 英寸`, item.width_mm && item.height_mm && `${item.width_mm} × ${item.height_mm} mm`].filter(Boolean).join(' · ') || '—',
    resolution: [item.width && `${item.width} × ${item.height}`, item.refresh_hz && `${item.refresh_hz} Hz`].filter(Boolean).join(' · ') || '—',
    native: item.native_width && item.native_height ? `${item.native_width} × ${item.native_height}` : '—',
    iface: [item.input_type, item.edid_version && `EDID ${item.edid_version}`].filter(Boolean).join(' · ') || '—',
  }));
  const audioRows = (hardware.audio || []).map((item, index) => ({ id: index, name: item.name || `音频设备 ${index + 1}` }));
  const errors = hardware.errors || [];
  return (
    <>
      <SectionHeading title="硬件配置" description="摘要、计算平台、存储与外设按类别展开" />
      <InfoCard title="硬件摘要" items={overview} column={3} bordered className="hardware-summary structured-card" />
      <div className="hardware-two-col">
        <InfoCard title="处理器" column={2} bordered className="structured-card" items={[['型号', cpu.name || '—'], ['核心 / 线程', `${cpu.cores || '—'} / ${cpu.threads || '—'}`], ['基础 / 最大频率', `${cpu.base_mhz ? `${cpu.base_mhz} MHz` : '—'} / ${cpu.max_mhz ? `${cpu.max_mhz} MHz` : '—'}`], ['插槽', cpu.socket || '—']]} />
        <InfoCard title="主板与 BIOS" column={2} bordered className="structured-card" items={[['主板', [board.manufacturer, board.product].filter(Boolean).join(' ') || '—'], ['BIOS 厂商', board.bios_vendor || '—'], ['BIOS 版本', board.bios_version || '—'], ['BIOS 日期', board.bios_date || '—']]} />
      </div>
      <RecordsTable title={`内存 · ${memoryRows.length} 条`} columns={[{ title: '插槽', dataIndex: 'slot' }, { title: '规格', dataIndex: 'spec' }, { title: '厂商', dataIndex: 'vendor' }]} records={memoryRows} empty="未采集到内存条明细" />
      <RecordsTable title={`磁盘 · ${diskRows.length} 块`} columns={[{ title: '型号', dataIndex: 'name' }, { title: '类型 / 总线', dataIndex: 'kind' }, { title: '容量', dataIndex: 'capacity' }, { title: '健康', dataIndex: 'health', render: (v) => <Tag color={v === '健康' ? 'green' : v === '警告' ? 'orange' : 'grey'}>{v}</Tag> }, { title: '分区使用量', dataIndex: 'partitions' }]} records={diskRows} empty="未采集到磁盘信息" />
      <RecordsTable title={`显卡 · ${gpuRows.length} 块`} columns={[{ title: '名称', dataIndex: 'name' }, { title: '厂商', dataIndex: 'vendor' }, { title: '显存', dataIndex: 'vram' }, { title: '驱动', dataIndex: 'driver' }]} records={gpuRows} empty="未采集到显卡信息" />
      <RecordsTable title={`显示器 · ${displayRows.length} 台`} columns={[
        { title: '显示器', dataIndex: 'name', render: (value, row) => <span>{value}{row.primary && <Tag color="blue" size="small" style={{ marginLeft: 6 }}>主屏</Tag>}</span> },
        { title: '厂商', dataIndex: 'manufacturer' }, { title: '序列号', dataIndex: 'serial' }, { title: '生产日期', dataIndex: 'made' },
        { title: '面板尺寸', dataIndex: 'panel' }, { title: '当前分辨率', dataIndex: 'resolution' }, { title: '原生分辨率', dataIndex: 'native' }, { title: '接口 / EDID', dataIndex: 'iface' },
      ]} records={displayRows} empty="未采集到显示器信息" />
      <RecordsTable title={`网络适配器 · ${networkRows.length} 个`} columns={[{ title: '名称', dataIndex: 'name' }, { title: '状态', dataIndex: 'state', render: (v) => <Tag color={v === '已连接' ? 'green' : 'grey'}>{v}</Tag> }, { title: 'MAC', dataIndex: 'mac' }, { title: 'IP 地址', dataIndex: 'address' }, { title: 'Wi-Fi', dataIndex: 'wifi' }, { title: '无线详情', dataIndex: 'wireless' }, { title: '链路速率', dataIndex: 'speed' }]} records={networkRows} empty="未采集到物理网卡" />
      <div className="hardware-two-col">
        <RecordsTable title={`音频设备 · ${audioRows.length} 个`} columns={[{ title: '名称', dataIndex: 'name' }]} records={audioRows} empty="未采集到音频设备" />
        <Card className="inner-card structured-card">
          <SectionTitle>采集信息</SectionTitle>
          <Descriptions className="info-descriptions" size="small" layout="vertical" bordered column={{ xs: 1, sm: 3 }} align="left" items={[
            { key: 'collected', label: '采集时间', children: hardware.collected_at ? humanTime(hardware.collected_at) : '—' },
            { key: 'elapsed', label: '采集耗时', children: hardware.elapsed_ms ? `${hardware.elapsed_ms} ms` : '—' },
            { key: 'errors', label: '采集异常', children: errors.length ? `${errors.length} 项` : '无' },
          ]} />
          {errors.length > 0 && (
            <Collapse className="hardware-collapse" items={[{
              key: 'errors',
              label: '查看采集异常',
              children: errors.map((item, index) => <div className="collect-error" key={index}><b>{item.section || '未知项目'}</b><span>{item.message || '采集失败'}</span></div>),
            }]} />
          )}
        </Card>
      </div>
    </>
  );
}

export function SoftwareView({ hardware }) {
  if (!hardware) return <Card className="inner-card"><Empty title="暂无软件快照" description="等待设备完成一次硬件信息采集。" /></Card>;
  const uniqueBy = (items, keyOf) => [...new Map(items.map((item) => [keyOf(item), item])).values()];
  const programs = uniqueBy(hardware.installed_programs || [], (item) => [item.name, item.version, item.publisher].map((v) => String(v || '').trim().toLocaleLowerCase()).join('|')).map((item, index) => ({ id: index, name: item.name || '未命名程序', version: item.version || '—', publisher: item.publisher || '—', installed: item.installed_on || '—' }));
  const hotfixes = uniqueBy(hardware.hotfixes || [], (item) => String(item.hotfix_id || item.id || item.description || '').trim().toLocaleLowerCase()).map((item, index) => ({ id: index, hotfix: item.hotfix_id || item.id || '—', description: item.description || '—', installed: item.installed_on || '—' }));
  return (
    <>
      <div className="stat-grid software-summary">
        <Stat label="已安装程序" value={`${programs.length} 项`} icon={<DesktopOutlined />} />
        <Stat label="Windows 更新" value={`${hotfixes.length} 项`} tone="green" icon={<HistoryOutlined />} />
        <Stat label="采集时间" value={hardware.collected_at ? humanTime(hardware.collected_at) : '—'} tone="blue" icon={<ReloadOutlined />} />
      </div>
      <Collapse className="software-collapse" defaultActiveKey={['programs', 'hotfixes']} items={[
        {
          key: 'programs',
          label: `已安装程序 · ${programs.length} 项`,
          children: <RecordsTable title="已安装程序" columns={[{ title: '程序名称', dataIndex: 'name' }, { title: '版本', dataIndex: 'version' }, { title: '发布者', dataIndex: 'publisher' }, { title: '安装日期', dataIndex: 'installed' }]} records={programs} empty="未采集到已安装程序" />,
        },
        {
          key: 'hotfixes',
          label: `Windows 更新 · ${hotfixes.length} 项`,
          children: <RecordsTable title="Windows 更新" columns={[{ title: 'KB 编号', dataIndex: 'hotfix' }, { title: '说明', dataIndex: 'description' }, { title: '安装日期', dataIndex: 'installed' }]} records={hotfixes} empty="未采集到 Windows 更新" />,
        },
      ]} />
    </>
  );
}

function flattenRows(value, prefix = '') {
  if (value == null) return [];
  if (typeof value !== 'object') return [[prefix || '值', String(value)]];
  if (Array.isArray(value)) return value.flatMap((item, index) => flattenRows(item, `${prefix}[${index + 1}]`));
  return Object.entries(value).flatMap(([key, item]) => flattenRows(item, prefix ? `${prefix} / ${key}` : key));
}

export function ObjectTable({ title, value, empty }) {
  const rows = flattenRows(value);
  return <RecordsTable title={title} columns={[{ title: '项目', dataIndex: 'name' }, { title: '信息', dataIndex: 'value' }]} records={rows.map(([name, v], id) => ({ id, name, value: v }))} empty={empty} />;
}

export function SerialTable({ serials, assetCode, matchedSerial }) {
  const rows = [];
  if (serials?.system_uuid) rows.push({ part: '整机', name: '系统 UUID', serial: serials.system_uuid });
  if (serials) {
    for (const [part, value] of Object.entries(serials)) {
      if (part === 'system_uuid' || part === 'errors' || part.endsWith('_at') || part.endsWith('_ms')) continue;
      const items = Array.isArray(value) ? value : value ? [value] : [];
      const labels = { computer: '整机', motherboard: '主板', bios: 'BIOS', disks: '磁盘', memory: '内存', displays: '显示器' };
      for (const item of items) if (item && typeof item === 'object') rows.push({ part: labels[part] || part, name: item.name || '—', serial: item.serial || '—' });
    }
  }
  const matches = (serial) => Boolean(matchedSerial && serial && String(serial).trim().toUpperCase() === String(matchedSerial).trim().toUpperCase());
  return <RecordsTable title="设备序列号" columns={[{ title: '部件', dataIndex: 'part' }, { title: '名称', dataIndex: 'name' }, { title: '序列号', dataIndex: 'serial' }, { title: '资产关联', render: (_, row) => matches(row.serial) ? <Tag color="green">资产编码 · {assetCode || '已匹配'}</Tag> : '—' }]} records={rows.map((row, id) => ({ ...row, id }))} empty="暂无序列号数据" />;
}

export function TelemetryView({ samples, range, setRange }) {
  const latest = samples.at(-1)?.payload;
  const rangeOptions = [{ value: 'recent', label: '近 1 小时' }, { value: 'hours6', label: '近 6 小时' }, { value: 'retained', label: '已保留数据' }];
  const gpuRows = (latest?.gpus || []).map((gpu, index) => ({ id: index, name: gpu.name || `显卡 ${index + 1}`, usage: formatPercent(gpu.usage_percent), temperature: gpu.temperature_celsius == null ? '—' : `${gpu.temperature_celsius} °C` }));
  const diskRows = (latest?.disks || []).map((disk, index) => ({ id: index, mount: disk.mount || `磁盘 ${index + 1}`, usage: formatPercent(disk.usage_percent), free: formatBytes(disk.free_bytes), total: formatBytes(disk.total_bytes) }));
  const batteryState = ({ charging: '充电中', discharging: '放电中', idle: '未充放电' })[latest?.battery?.state] || '未检测到';
  const summary = latest ? [
    { name: 'CPU 使用率', value: formatPercent(latest.cpu?.usage_percent), hint: `${latest.cpu?.logical_cores || '—'} 个逻辑核心` },
    { name: '内存使用率', value: formatPercent(latest.memory?.usage_percent), hint: `${formatBytes(latest.memory?.used_bytes)} / ${formatBytes(latest.memory?.total_bytes)}` },
    { name: '当前网络', value: latest.wifi?.ssid || '有线或未识别', hint: latest.wifi?.signal_percent == null ? '网络详情请查看硬件配置' : `Wi‑Fi 信号 ${latest.wifi.signal_percent}%` },
    { name: '电源状态', value: latest.battery?.charge_percent == null ? batteryState : formatPercent(latest.battery.charge_percent), hint: latest.battery?.charge_percent == null ? '台式机通常不提供电池数据' : batteryState },
  ] : [];
  const points = (field) => thinPoints(samples.map((row) => ({ time: row.received_at, value: field(row.payload) })).filter((v) => v.value != null));
  const cpuSeries = React.useMemo(() => [
    { name: 'CPU', color: '#6bbcff', values: points((p) => p.cpu?.usage_percent) },
    { name: '内存', color: '#a78bfa', values: points((p) => p.memory?.usage_percent) },
  ], [samples]);
  return (
    <>
      <div className="card-toolbar telemetry-toolbar">
        <div>
          <SectionTitle>实时状态</SectionTitle>
          <Text type="secondary">最近一次采集的资源状态；历史范围仅影响下方趋势和明细。</Text>
        </div>
        <Select value={range} onChange={setRange} options={rangeOptions} />
      </div>
      {latest ? (
        <div className="telemetry-summary">
          {summary.map((row) => (
            <Card className="telemetry-stat" key={row.name}>
              <Text type="secondary">{row.name}</Text>
              <div className="stat-value">{row.value}</div>
              <Text type="secondary" size="small">{row.hint}</Text>
            </Card>
          ))}
        </div>
      ) : <Empty title="暂无实时状态" description="设备上报遥测后会在这里显示。" />}
      <LineChart title="CPU 与内存使用率" series={cpuSeries} unit="%" max={100} empty="当前范围暂无使用率历史" />
      <div className="hardware-two-col">
        <RecordsTable title={`显卡状态 · ${gpuRows.length} 块`} columns={[{ title: '显卡', dataIndex: 'name' }, { title: '使用率', dataIndex: 'usage' }, { title: '温度', dataIndex: 'temperature' }]} records={gpuRows} empty="暂无显卡实时数据" />
        <RecordsTable title={`磁盘空间 · ${diskRows.length} 个分区`} columns={[{ title: '分区', dataIndex: 'mount' }, { title: '已用', dataIndex: 'usage' }, { title: '剩余空间', dataIndex: 'free' }, { title: '总容量', dataIndex: 'total' }]} records={diskRows} empty="暂无磁盘实时数据" />
      </div>
    </>
  );
}

export function NetworkView({ data, period, setPeriod, loading = false }) {
  const options = [{ value: 'point', label: '点' }, { value: 'day', label: '天' }, { value: 'week', label: '周' }, { value: 'month', label: '月' }];
  const ticks = data?.ticks || [];
  const pings = data?.pings || [];
  const targets = ['server', 'gateway', 'internet'];
  const names = { server: '服务器', gateway: '默认网关', internet: 'news.qq.com' };
  const colors = { server: '#6bbcff', gateway: '#51d0a3', internet: '#ffb86b' };
  const dashes = { server: undefined, gateway: '8 5', internet: '2 4' };
  // 服务端以 NULL 表示无法估算该采样间隔的流量。保留空值，不能误画成 0 流量。
  const traffic = (data?.samples || []).map((sample) => ({
    time: sample.observed_at,
    receive: Number.isFinite(Number(sample.received_bytes)) && Number(sample.received_bytes) >= 0 ? Number(sample.received_bytes) : null,
    send: Number.isFinite(Number(sample.sent_bytes)) && Number(sample.sent_bytes) >= 0 ? Number(sample.sent_bytes) : null,
  }));
  const wifi = data?.wifi || [];
  const pingLines = targets.map((target) => ({ name: names[target], dash: dashes[target], values: thinPoints(pings.filter((item) => item.target === target).map((item) => ({ time: item.observed_at, value: item.success ? 100 : 0 }))), color: colors[target] }));
  const latencyLines = targets.map((target) => ({ name: names[target], dash: dashes[target], values: thinPoints(pings.filter((item) => item.target === target && item.success && item.latency_ms != null).map((item) => ({ time: item.observed_at, value: item.latency_ms }))), color: colors[target] }));
  const wifiRateLines = [{ name: '接收', color: '#6bbcff', values: thinPoints(wifi.filter((v) => v.receive_mbps != null).map((v) => ({ time: v.observed_at, value: v.receive_mbps }))) }, { name: '发送', color: '#ffb86b', values: thinPoints(wifi.filter((v) => v.transmit_mbps != null).map((v) => ({ time: v.observed_at, value: v.transmit_mbps }))) }];
  const trafficLines = [
    { name: '下载', color: '#6bbcff', values: thinPoints(traffic.map((item) => ({ time: item.time, value: item.receive == null ? null : item.receive / (1024 * 1024) }))) },
    { name: '上传', color: '#a78bfa', values: thinPoints(traffic.map((item) => ({ time: item.time, value: item.send == null ? null : item.send / (1024 * 1024) }))) },
  ];
  // Both arrays are ascending; walk them once instead of rescanning and reparsing
  // every sample for every tick (which freezes the UI for week/month ranges).
  const sampleTimes = (data?.samples || []).map((sample) => Date.parse(sample.observed_at)).filter(Number.isFinite);
  let sampleCursor = 0;
  const onlinePoints = ticks.map((time) => {
    const tick = Date.parse(time);
    while (sampleCursor < sampleTimes.length && sampleTimes[sampleCursor] < tick - 120000) sampleCursor += 1;
    return { time, value: sampleCursor < sampleTimes.length && sampleTimes[sampleCursor] <= tick + 120000 ? 100 : 0 };
  });
  const totalReceived = traffic.reduce((sum, item) => sum + (item.receive ?? 0), 0);
  const totalSent = traffic.reduce((sum, item) => sum + (item.send ?? 0), 0);
  const incompleteTrafficIntervals = traffic.filter((item) => item.receive == null || item.send == null).length;
  const currentWifi = wifi.at(-1);
  const trafficHint = incompleteTrafficIntervals ? `含 ${incompleteTrafficIntervals} 个未采集区间，未计入累计流量` : '全部采样区间均已统计';
  return (
    <>
      <div className="card-toolbar">
        <div>
          <SectionTitle>历史网络统计</SectionTitle>
          <Text type="secondary">{data?.started_at ? `开始采集 ${humanTime(data.started_at)}` : '暂无起始采样'} · 图表按选择的时间范围汇总</Text>
        </div>
        <Radio.Group className="period-segment" optionType="button" buttonStyle="solid" size="small" aria-label="网络统计时间范围" value={period} onChange={(event) => setPeriod(event?.target?.value ?? event)} options={options} />
      </div>
      <Spin spinning={loading}>
        <div className="network-summary-grid">
          <Stat label="在线率" value={data?.total_ticks ? `${(data.online_ticks * 100 / data.total_ticks).toFixed(1)}%` : '—'} />
          <Stat label="已统计下载流量" value={formatBytes(totalReceived)} tone="blue" />
          <Stat label="已统计上传流量" value={formatBytes(totalSent)} tone="green" />
          <Stat label="当前无线网络" value={currentWifi?.ssid || '未连接'} tone="orange" />
        </div>
        <LineChart title="设备在线率" points={thinPoints(onlinePoints)} unit="%" color="#51d0a3" max={100} empty="当前时段没有在线监测记录" />
        <LineChart title="采样区间流量" series={trafficLines} unit=" MB" empty="当前时段暂无网络流量采样" />
        <Text type="secondary" size="small">流量按客户端上报速率与实际采样间隔估算；{trafficHint}。</Text>
        <LineChart title="Wi-Fi 信号强度" points={thinPoints(wifi.filter((v) => v.signal_percent != null).map((v) => ({ time: v.observed_at, value: v.signal_percent })))} unit="%" color="#51d0a3" max={100} empty="当前时段暂无 Wi-Fi 历史数据" />
        <LineChart title="Wi-Fi 链路速率" series={wifiRateLines} unit=" Mbps" empty="当前时段暂无 Wi-Fi 速率数据" />
        <LineChart title="客户端 Ping 连通率" series={pingLines} unit="%" max={100} empty="当前时段暂无 Ping 数据" />
        <LineChart title="客户端 Ping 延迟" series={latencyLines} unit=" ms" empty="当前时段暂无 Ping 延迟数据" />
      </Spin>
    </>
  );
}
