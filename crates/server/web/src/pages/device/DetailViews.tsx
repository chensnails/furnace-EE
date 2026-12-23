import React from 'react';
import { Alert, Button, Card, Collapse, Descriptions, Radio, Select, Space, Spin, Tag, Typography } from 'antd';
import { AppstoreOutlined, DesktopOutlined, HistoryOutlined, ReloadOutlined } from '@ant-design/icons';
import Empty from '../../components/Empty';
import SectionTitle from '../../components/SectionTitle';
import { RecordsTable } from '../../components/RecordsTable';
import { InfoCard, SectionHeading } from '../../components/InfoCard';
import { Stat } from '../../components/Stat';
import { LineChart } from '../../components/LineChart';
import { formatBytes, formatPercent, humanTime, thinPoints } from '../../lib/format';
import { isOnline } from '../../lib/device';
import UsageValue, { SignalValue } from '../../components/UsageValue';

const { Text } = Typography;
const collectionStates: Record<string, string> = { success: '已采集', partial: '部分采集', empty: '无数据或不支持', timeout: '采集超时', permission_denied: '权限不足', failed: '采集失败' };

export function OverviewView({ current, snapshots, agnetStatus, onOpenAssets }: any) {
  const suggestion = current.asset_match_state === 'suggested' && current.asset_suggestion_code;
  const identity = [
    ['设备名称', current.note || current.hostname || '未命名设备'],
    ['主机名', current.hostname || '—'],
    ['设备类型', current.client_kind === 'probe' ? 'agnet 后台节点' : '桌面客户端'],
    ['厂商 / 型号', [current.manufacturer, current.model].filter(Boolean).join(' ') || '—'],
    ['操作系统', current.os_name || '—'],
    ['使用人', current.user_name || '—'],
    ['资产编码', current.asset_code || '—'],
    ['历史资产匹配', <Space size="small" wrap><Tag color={current.asset_match_state ? 'orange' : 'default'}>{current.asset_match_state ? '历史记录，待核对' : '无历史记录'}</Tag>{onOpenAssets && <a href="#/assets" onClick={(event) => { event.preventDefault(); onOpenAssets(current.client_id); }}>核对资产</a>}</Space>],
    ...(suggestion ? [['历史候选', <Space size="small" wrap><Tag color="orange">{current.asset_suggestion_code}</Tag><Text type="secondary">历史结果仅供参考</Text>{onOpenAssets && <a href="#/assets" onClick={(event) => { event.preventDefault(); onOpenAssets(current.client_id); }}>前往核对</a>}</Space>, 3]] : []),
    ...(current.asset_matched_serial ? [['匹配序列号', current.asset_matched_serial]] : []),
  ];
  const runtime = [
    ['最近上报', humanTime(current.last_seen)],
    ['客户端版本', current.app_version || '—'],
    ['硬件快照', `${snapshots.length} 个版本`],
    ['部件变更', `${current.part_change_versions || 0} 个版本`],
    ...(agnetStatus ? [['agnet 服务', `${agnetStatus.service || '—'} · 自动更新${agnetStatus.auto_update ? '已开启' : '已关闭'}`]] : []),
  ];
  return (
    <>
      <SectionHeading title="设备概况" description="设备身份、资产归属、在线状态与采集版本摘要" />
      <div className="stat-grid overview-kpis">
        <Stat label="连接状态" value={isOnline(current) ? '在线' : '离线'} tone={isOnline(current) ? 'green' : undefined} />
        <Stat label="CPU 使用率" value={<UsageValue value={current.cpu_percent} />} />
        <Stat label="内存使用率" value={<UsageValue value={current.memory_percent} />} />
      </div>
      {!isOnline(current) && <Alert type="warning" showIcon title="设备离线" description={`资源使用率来自最近一次上报：${humanTime(current.last_seen)}`} />}
      <InfoCard title="设备身份" description="用于识别终端与核对资产归属" items={identity} column={{ xs: 1, sm: 2, md: 3, lg: 4 }} layout="vertical" className="overview-card identity-properties" />
      <InfoCard title="运行状态" description="最近连接、客户端和采集状态" items={runtime} column={{ xs: 1, sm: 2, md: 3, lg: 4 }} layout="vertical" className="overview-card identity-properties" />
    </>
  );
}

export function HardwareView({ hardware }: any) {
  if (!hardware) return <Card className="inner-card"><Empty title="暂无硬件快照" description="等待设备完成一次硬件信息采集。" /></Card>;
  const cpu = hardware.cpu || {};
  const memory = hardware.memory || {};
  const board = hardware.motherboard || {};
  const overview = [
    ['整机', [hardware.computer?.manufacturer, hardware.computer?.model].filter(Boolean).join(' ') || '—'],
    ['处理器', cpu.name || '—'],
    ['内存', memory.total_bytes ? formatBytes(memory.total_bytes) : '—'],
    ['主板', [board.manufacturer, board.product].filter(Boolean).join(' ') || '—'],
  ];
  const diskRows = (hardware.disks || []).map((disk, index) => ({
    id: index,
    name: disk.model || `磁盘 ${index + 1}`,
    kind: [disk.media, disk.bus].filter(Boolean).join(' · ') || '—',
    capacity: disk.size_bytes ? formatBytes(disk.size_bytes) : '—',
    health: disk.health || '未知',
  }));
  const memoryRows = (memory.modules || []).map((item, index) => ({
    id: index,
    slot: item.slot || `插槽 ${index + 1}`,
    spec: [item.kind, item.capacity_bytes && formatBytes(item.capacity_bytes), item.configured_mts && `${item.configured_mts} MT/s`].filter(Boolean).join(' · ') || '—',
    vendor: item.manufacturer || '—',
    part: item.part_number || '—',
    rated: item.rated_mts == null ? '—' : `${item.rated_mts} MT/s`,
  }));
  const gpuRows = (hardware.gpus || []).map((gpu, index) => ({ id: index, name: gpu.name || `显卡 ${index + 1}`, vendor: gpu.vendor || '—', vram: gpu.vram_bytes ? formatBytes(gpu.vram_bytes) : '—', driver: gpu.driver_version || '—', date: gpu.driver_date || '—' }));
  const diskHealthRows = (hardware.disks || []).map((disk, index) => {
    const health = disk.health_detail || {};
    const value = (item, unit = '') => item == null ? '—' : `${item}${unit}`;
    return { id: index, name: disk.model || `磁盘 ${index + 1}`, source: health.source || '未提供', life: value(health.life_left_percent, '%'), temperature: value(health.temperature_celsius, ' °C'), temperatureMax: value(health.temperature_max_celsius, ' °C'), wear: value(health.wear_percent, '%'), hours: value(health.power_on_hours, ' 小时'), cycles: value(health.power_cycles), errors: value(health.media_errors), readErrors: value(health.read_errors_uncorrected), writeErrors: value(health.write_errors_uncorrected), written: health.written_bytes == null ? '—' : formatBytes(health.written_bytes), read: health.read_bytes == null ? '—' : formatBytes(health.read_bytes), unsafe: value(health.unsafe_shutdowns), warning: value(health.critical_warning), reallocated: value(health.reallocated_sectors), pending: value(health.pending_sectors), uncorrectable: value(health.uncorrectable_sectors) };
  });
  const partitions = (hardware.disks || []).flatMap((disk, index) => (disk.partitions || []).map((part, partIndex) => ({ id: `${index}-${partIndex}`, disk: disk.model || `磁盘 ${index + 1}`, letter: part.letter || '—', total: part.total_bytes == null ? '—' : formatBytes(part.total_bytes), free: part.free_bytes == null ? '—' : formatBytes(part.free_bytes) })));
  const networkRows = (hardware.network || []).map((item, index) => ({
    id: index,
    name: item.name || `网卡 ${index + 1}`,
    mac: item.mac_address || '—',
    kind: item.wifi ? '无线网卡' : '网络适配器',
    addresses: (item.ip_addresses || []).join('、') || '—',
    connection: item.connected ? '已连接' : '未连接',
    speed: item.speed_mbps == null ? '—' : `${item.speed_mbps} Mbps`,
    wifi: item.wifi,
  }));
  const displayRows = (hardware.displays || []).map((item, index) => ({
    id: index,
    name: item.name || `显示器 ${index + 1}`,
    primary: item.primary,
    manufacturer: item.manufacturer || '—',
    serial: item.serial || '—',
    serialSource: ({ edid_text: 'EDID 文本', wmi: 'Windows WMI', edid_numeric: 'EDID 数字（待核对）' })[item.serial_source] || '来源未知',
    made: item.manufactured || '—',
    panel: [item.diagonal_inch && `${item.diagonal_inch} 英寸`, item.width_mm && item.height_mm && `${item.width_mm} × ${item.height_mm} mm`].filter(Boolean).join(' · ') || '—',
    resolution: [item.width && `${item.width} × ${item.height}`, item.refresh_hz && `${item.refresh_hz} Hz`].filter(Boolean).join(' · ') || '—',
    native: item.native_width && item.native_height ? `${item.native_width} × ${item.native_height}` : '—',
    iface: [item.input_type, item.edid_version && `EDID ${item.edid_version}`].filter(Boolean).join(' · ') || '—',
  }));
  const audioRows = (hardware.audio || []).map((item, index) => ({ id: index, name: item.name || `音频设备 ${index + 1}` }));
  const errors = hardware.errors || [];
  const collectionIssues = (hardware.collection_status || []).filter((item) => ['partial', 'timeout', 'permission_denied', 'failed'].includes(item.state) || (item.section === '硬盘健康数据' && item.state === 'empty'));
  const collectionIssueMap = new Map<string, string>();
  collectionIssues.forEach((item) => collectionIssueMap.set(item.section || '未知项目', `${item.section || '未知项目'}：${collectionStates[item.state] || '采集异常'}`));
  errors.forEach((item) => {
    const label = item.section || item.message || '未知项目';
    if (!collectionIssueMap.has(label)) collectionIssueMap.set(label, label);
  });
  const collectionIssueLabels = [...collectionIssueMap.values()];
  return (
    <>
      <SectionHeading title="硬件配置" description="摘要、计算平台、存储与外设按类别展开" />
      {collectionIssueLabels.length > 0 && <Alert type="warning" showIcon title={`${collectionIssueLabels.length} 个采集项目需关注`} description={`${collectionIssueLabels.join('；')}。完整错误详情见下方“采集信息”。`} />}
      <InfoCard title="硬件摘要" items={overview} column={2} bordered className="hardware-summary structured-card" />
      <div className="hardware-two-col">
        <InfoCard title="处理器" column={2} bordered className="structured-card" items={[['型号', cpu.name || '—'], ['核心 / 线程', `${cpu.cores || '—'} / ${cpu.threads || '—'}`], ['基础 / 最大频率', `${cpu.base_mhz ? `${cpu.base_mhz} MHz` : '—'} / ${cpu.max_mhz ? `${cpu.max_mhz} MHz` : '—'}`], ['插槽', cpu.socket || '—']]} />
        <InfoCard title="主板与 BIOS" column={2} bordered className="structured-card" items={[['主板', [board.manufacturer, board.product].filter(Boolean).join(' ') || '—'], ['BIOS 厂商', board.bios_vendor || '—'], ['BIOS 版本', board.bios_version || '—'], ['BIOS 日期', board.bios_date || '—']]} />
      </div>
      <InfoCard title="系统信息" column={3} items={[[ '系统版本', hardware.os?.display_version || '—' ], [ '构建号', hardware.os?.build || '—' ], [ '系统架构', hardware.os?.arch || '—' ], [ '安装日期', hardware.os?.install_date || '—' ], [ '内存通道', memory.channels || '—' ], [ '处理器厂商', cpu.vendor || '—' ]]} />
      {(cpu.caches?.length > 0 || cpu.features?.length > 0) && <InfoCard title="处理器扩展信息" column={1} items={[[ '缓存', (cpu.caches || []).map((cache) => `L${cache.level} ${cache.kind} · ${cache.size_kb} KB × ${cache.count}`).join('；') || '—' ], [ '指令集', (cpu.features || []).join('、') || '—' ]]} />}
      <RecordsTable title={`内存 · ${memoryRows.length} 条`} columns={[{ title: '插槽', dataIndex: 'slot' }, { title: '规格', dataIndex: 'spec' }, { title: '厂商', dataIndex: 'vendor' }, { title: '料号', dataIndex: 'part' }, { title: '标称速率', dataIndex: 'rated' }]} records={memoryRows} empty="未采集到内存条明细" />
      <RecordsTable title={`磁盘设备 · ${diskRows.length} 块`} columns={[{ title: '型号', dataIndex: 'name' }, { title: '类型 / 总线', dataIndex: 'kind' }, { title: '容量', dataIndex: 'capacity' }, { title: '健康状态', dataIndex: 'health', render: (v) => <Tag color={v === '健康' ? 'green' : v === '警告' ? 'orange' : v === '异常' ? 'red' : 'default'}>{v}</Tag> }]} records={diskRows} empty="未采集到磁盘设备" />
      <RecordsTable title="磁盘分区" columns={[{ title: '磁盘', dataIndex: 'disk' }, { title: '盘符', dataIndex: 'letter' }, { title: '容量', dataIndex: 'total' }, { title: '可用空间', dataIndex: 'free' }]} records={partitions} empty="未采集到分区信息" />
      {diskHealthRows.length > 0 && <Collapse className="hardware-collapse" items={diskHealthRows.map((disk) => ({ key: String(disk.id), label: `磁盘健康 · ${disk.name} · 寿命 ${disk.life} · 温度 ${disk.temperature}`, children: <InfoCard title="SMART 与系统健康计数" description="优先显示磁盘 SMART；缺项时补充 Windows 存储可靠性计数器。不同磁盘或控制器可能不提供全部指标。" column={3} items={[[ '数据来源', disk.source ], [ '估算剩余寿命', disk.life ], [ '磨损指标', disk.wear ], [ '当前温度', disk.temperature ], [ '最高工作温度', disk.temperatureMax ], [ '通电时间', disk.hours ], [ '通电次数', disk.cycles ], [ '介质错误', disk.errors ], [ '未修正读取错误', disk.readErrors ], [ '未修正写入错误', disk.writeErrors ], [ '累计写入', disk.written ], [ '累计读取', disk.read ], [ '异常断电', disk.unsafe ], [ '严重警告', disk.warning ], [ '重映射扇区', disk.reallocated ], [ '待映射扇区', disk.pending ], [ '不可校正扇区', disk.uncorrectable ]]} /> }))} />}
      <RecordsTable title={`显卡 · ${gpuRows.length} 块`} columns={[{ title: '名称', dataIndex: 'name' }, { title: '厂商', dataIndex: 'vendor' }, { title: '显存', dataIndex: 'vram' }, { title: '驱动', dataIndex: 'driver' }, { title: '驱动日期', dataIndex: 'date' }]} records={gpuRows} empty="未采集到显卡信息" />
      {displayRows.length ? displayRows.map((display) => <InfoCard key={display.id} title={`显示器 · ${display.name}${display.primary ? '（主屏）' : ''}`} column={3} items={[[ '厂商', display.manufacturer ], [ '序列号', display.serial ], [ '序列号来源', display.serialSource ], [ '生产日期', display.made ], [ '面板尺寸', display.panel ], [ '当前分辨率', display.resolution ], [ '原生分辨率', display.native ], [ '接口 / EDID', display.iface ]]} />) : <RecordsTable title="显示器 · 0 台" columns={[]} records={[]} empty="未采集到显示器信息" />}
      <Text type="secondary">以下网卡连接状态和地址来自硬件快照（{hardware.collected_at ? humanTime(hardware.collected_at) : '采集时间未知'}）；当前网络请查看实时状态。</Text>
      {networkRows.length ? networkRows.map((adapter) => <InfoCard key={adapter.id} title={`网络适配器 · ${adapter.name}`} column={3} items={[[ '类型', adapter.kind ], [ '快照连接状态', adapter.connection ], [ '速率', adapter.speed ], [ 'MAC 地址', adapter.mac ], [ 'IP 地址', adapter.addresses ], [ '无线网络', adapter.wifi ? [adapter.wifi.ssid, adapter.wifi.signal_percent == null ? null : `信号 ${adapter.wifi.signal_percent}%`, adapter.wifi.channel == null ? null : `信道 ${adapter.wifi.channel}`, adapter.wifi.frequency_mhz == null ? null : `${adapter.wifi.frequency_mhz} MHz`, adapter.wifi.rx_mbps == null ? null : `接收 ${adapter.wifi.rx_mbps} Mbps`, adapter.wifi.tx_mbps == null ? null : `发送 ${adapter.wifi.tx_mbps} Mbps`].filter(Boolean).join(' · ') || '—' : '—' ]]} />) : <RecordsTable title="网络适配器 · 0 个" columns={[]} records={[]} empty="未采集到网卡信息" />}
      <div className="hardware-two-col">
        <RecordsTable title={`音频设备 · ${audioRows.length} 个`} columns={[{ title: '名称', dataIndex: 'name' }]} records={audioRows} empty="未采集到音频设备" />
        {hardware.battery && <InfoCard title="电池" column={2} className="structured-card" items={[
          ['名称', hardware.battery.name || '—'],
          ['设计容量', hardware.battery.design_mwh == null ? '—' : `${hardware.battery.design_mwh} mWh`],
          ['满充容量', hardware.battery.full_mwh == null ? '—' : `${hardware.battery.full_mwh} mWh`],
          ['损耗', formatPercent(hardware.battery.wear_percent)],
        ]} />}
        <Card className="inner-card structured-card">
          <SectionTitle>采集信息</SectionTitle>
          <Descriptions className="info-descriptions" size="small" layout="vertical" bordered column={{ xs: 1, sm: 3 }} items={[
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
          {hardware.collection_status?.length > 0 ? <Collapse className="hardware-collapse" items={[{ key: 'status', label: '查看各项采集状态', children: <Space wrap>{hardware.collection_status.map((item, index) => <Tag key={index} color={item.state === 'success' ? 'green' : item.state === 'empty' ? 'default' : 'orange'} title={item.detail || undefined}>{item.section}：{collectionStates[item.state] || '未知'}</Tag>)}</Space> }]} /> : <Text type="secondary">此快照未提供分项采集状态</Text>}
        </Card>
      </div>
    </>
  );
}

export function SoftwareView({ hardware, refresh }: any) {
  if (!hardware) return <Card className="inner-card"><Empty title="暂无软件快照" description="等待设备完成一次硬件信息采集。" /></Card>;
  const uniqueBy = (items: any[], keyOf: (item: any) => string) => [...new Map(items.map((item) => [keyOf(item), item])).values()];
  const identity = (item: any) => [item.name, item.version, item.publisher].map((v) => String(v || '').trim().toLocaleLowerCase()).join('|');
  const source = (item: any) => String(item.source || 'registry').toLocaleLowerCase();
  const allPrograms = hardware.installed_programs || [];
  const mapProgram = (item: any, index: number) => ({ id: index, name: item.name || '未命名程序', version: item.version || '—', publisher: item.publisher || '—', installed: item.installed_on || '—' });
  // 注册表卸载项与商店应用是两套独立口径：主表只展示 Win32 程序，AppX 单独一栏，避免系统包混入软件基线。
  const programs = uniqueBy(allPrograms.filter((item: any) => source(item) !== 'appx'), identity)
    .sort((a, b) => {
      const dateOrder = String(b.installed_on || '').localeCompare(String(a.installed_on || ''));
      if (dateOrder !== 0) return dateOrder;
      return String(a.name || '').localeCompare(String(b.name || ''));
    })
    .map(mapProgram);
  const appxPrograms = uniqueBy(allPrograms.filter((item: any) => source(item) === 'appx'), identity)
    .sort((a, b) => String(a.name || '').localeCompare(String(b.name || '')))
    .map(mapProgram);
  const hotfixes = uniqueBy(hardware.hotfixes || [], (item) => String(item.hotfix_id || item.id || item.description || '').trim().toLocaleLowerCase()).map((item, index) => ({ id: index, hotfix: item.hotfix_id || item.id || '—', description: item.description || '—', installed: item.installed_on || '—' }));
  const refreshState = refresh?.state || 'idle';
  const refreshing = refreshState === 'working';
  const collapseItems: any[] = [
    {
      key: 'programs',
      label: `已安装程序 · ${programs.length} 项`,
      children: <RecordsTable title="已安装程序" columns={[{ title: '程序名称', dataIndex: 'name' }, { title: '版本', dataIndex: 'version' }, { title: '发布者', dataIndex: 'publisher' }, { title: '安装日期', dataIndex: 'installed' }]} records={programs} empty="未采集到已安装程序" />,
    },
  ];
  if (appxPrograms.length > 0) {
    collapseItems.push({
      key: 'appx',
      label: `商店应用（AppX） · ${appxPrograms.length} 项`,
      children: <RecordsTable title="商店应用（AppX）" columns={[{ title: '应用包名', dataIndex: 'name' }, { title: '版本', dataIndex: 'version' }, { title: '发布者', dataIndex: 'publisher' }]} records={appxPrograms} empty="未采集到商店应用" />,
    });
  }
  collapseItems.push({
    key: 'hotfixes',
    label: `Windows 更新 · ${hotfixes.length} 项`,
    children: <RecordsTable title="Windows 更新" columns={[{ title: 'KB 编号', dataIndex: 'hotfix' }, { title: '说明', dataIndex: 'description' }, { title: '安装日期', dataIndex: 'installed' }]} records={hotfixes} empty="未采集到 Windows 更新" />,
  });
  return (
    <>
      {refresh && (
        <div className="card-toolbar software-refresh-bar">
          <Text type="secondary">采集端在启动及每 6 小时上报一次软件清单；刚安装或卸载软件时可立即刷新，通常 30 秒内完成。</Text>
          <Button type="primary" icon={<ReloadOutlined />} loading={refreshing} disabled={refresh.disabled || refreshing} onClick={refresh.onRefresh}>
            {refreshing ? '等待采集端上报…' : '立即刷新软件清单'}
          </Button>
        </div>
      )}
      {refresh?.message && (
        <Alert className="software-refresh-alert" showIcon type={refreshState === 'error' ? 'warning' : 'success'} title={refresh.message} closable onClose={refresh.onClose} />
      )}
      <div className="stat-grid software-summary">
        <Stat label="已安装程序" value={`${programs.length} 项`} icon={<DesktopOutlined />} description={appxPrograms.length > 0 ? `另含商店应用 ${appxPrograms.length} 项` : undefined} />
        <Stat label="Windows 更新" value={`${hotfixes.length} 项`} tone="green" icon={<HistoryOutlined />} />
        <Stat label="采集时间" value={hardware.collected_at ? humanTime(hardware.collected_at) : '—'} tone="blue" icon={<ReloadOutlined />} />
      </div>
      {appxPrograms.length > 0 && (
        <Text type="secondary" className="software-appx-note"><AppstoreOutlined /> 商店应用（AppX）来自应用商店包清单，作为独立来源展示，不参与软件基线匹配。</Text>
      )}
      <Collapse className="software-collapse" defaultActiveKey={['programs', 'hotfixes']} items={collapseItems} />
    </>
  );
}

function flattenRows(value, prefix = '') {
  if (value == null) return [];
  if (typeof value !== 'object') return [[prefix || '值', String(value)]];
  if (Array.isArray(value)) return value.flatMap((item, index) => flattenRows(item, `${prefix}[${index + 1}]`));
  return Object.entries(value).flatMap(([key, item]) => flattenRows(item, prefix ? `${prefix} / ${key}` : key));
}

export function ObjectTable({ title, value, empty }: any) {
  const rows = flattenRows(value);
  return <RecordsTable title={title} columns={[{ title: '项目', dataIndex: 'name' }, { title: '信息', dataIndex: 'value' }]} records={rows.map(([name, v], id) => ({ id, name, value: v }))} empty={empty} />;
}

export function SerialTable({ serials, assetCode, matchedSerial, componentLinks = [] }: any) {
  const rows: any[] = []
  if (serials?.system_uuid) rows.push({ part: '整机', name: '系统 UUID', serial: serials.system_uuid });
  if (serials) {
    for (const [part, value] of Object.entries(serials)) {
      if (['system_uuid', 'errors', 'serial_evidence', 'collection_status'].includes(part) || part.endsWith('_at') || part.endsWith('_ms')) continue;
      const items = Array.isArray(value) ? value : value ? [value] : [];
      const labels = { computer: '整机', motherboard: '主板', bios: 'BIOS', disks: '磁盘', memory: '内存', displays: '显示器' };
      for (const item of items as any[]) if (item && typeof item === 'object') rows.push({ part: (labels as any)[part] || part, name: item.name || '—', serial: item.serial || '—' });
    }
  }
  const matches = (serial) => Boolean(matchedSerial && serial && String(serial).trim().toUpperCase() === String(matchedSerial).trim().toUpperCase());
  const canonical = (value) => String(value || '').replace(/[^a-z0-9]/gi, '').toUpperCase();
  return <>{serials?.errors?.length > 0 && <Card className="inner-card" size="small"><SectionTitle>序列号采集异常</SectionTitle>{serials.errors.map((item, index) => <div className="collect-error" key={index}><b>{item.section || '未知项目'}</b><span>{item.message || '采集失败'}</span></div>)}</Card>}<RecordsTable title="设备序列号" columns={[{ title: '部件', dataIndex: 'part' }, { title: '名称', dataIndex: 'name' }, { title: '序列号', dataIndex: 'serial' }, { title: '资产关联', render: (_, row) => {
    const kind = row.part === '整机' && row.name !== '系统 UUID' ? 'computer' : row.part === '显示器' ? 'display' : '';
    const item = componentLinks.find((entry) => entry.part_kind === kind && canonical(entry.serial) === canonical(row.serial));
    if (item?.link) return <Space wrap><Tag color={item.duplicate || item.shared_serial || !item.link_current || item.serial_changed ? 'orange' : 'green'}>{item.duplicate || item.shared_serial || !item.link_current || item.serial_changed ? '待核对' : '已确认'}</Tag><span>{item.link_current?.asset_code || item.link.asset_code || '—'} · {item.link_current?.user_name || item.link.user_name || '未登记使用人'}</span></Space>;
    if (item?.shared_serial || item?.duplicate) return <Tag color="orange">序列号重复，待核对</Tag>;
    return matches(row.serial) ? <Tag color="orange">历史匹配 · {assetCode || '待核对'}</Tag> : '—';
  } }]} records={rows.map((row, id) => ({ ...row, id }))} empty="暂无序列号数据" />{serials?.serial_evidence?.length > 0 && <RecordsTable title="整机序列号来源" columns={[{title:'来源',dataIndex:'source'},{title:'读取值',dataIndex:'serial'},{title:'状态',render:(_, row) => row.selected ? <Tag color="blue">当前采用</Tag> : <Tag>备用来源</Tag>}]} records={serials.serial_evidence.map((item,id) => ({...item,id}))} empty="暂无来源信息" />}{serials?.collection_status?.length > 0 && <Card className="inner-card" size="small"><SectionTitle>序列号采集状态</SectionTitle><Space wrap>{serials.collection_status.map((item, index) => <Tag key={index} color={item.state === 'success' ? 'green' : item.state === 'empty' ? 'default' : 'orange'} title={item.detail || undefined}>{item.section}：{collectionStates[item.state] || '未知'}</Tag>)}</Space></Card>}</>;
}

export function TelemetryView({ samples, backfill = [], range, setRange, current }: any) {
  const latestSample = samples.at(-1);
  const latest = latestSample?.payload;
  const sampledAt = latest?.collected_at || latestSample?.received_at;
  const sampleTime = sampledAt ? Date.parse(sampledAt) : NaN;
  const interval = Number(latest?.sampling_interval_seconds);
  const staleAfter = Number.isFinite(interval) && interval > 0 ? Math.max(120, interval * 3) : 120;
  const stale = !Number.isFinite(sampleTime) || Date.now() - sampleTime > staleAfter * 1000 || !isOnline(current || {});
  const rangeOptions = [{ value: 'recent', label: '近 1 小时' }, { value: 'hours6', label: '近 6 小时' }, { value: 'retained', label: '已保留数据' }];
  const gpuRows = (latest?.gpus || []).map((gpu, index) => ({ id: index, name: gpu.name || `显卡 ${index + 1}`, usage: formatPercent(gpu.usage_percent), temperature: gpu.temperature_celsius == null ? '—' : `${gpu.temperature_celsius} °C` }));
  const diskRows = (latest?.disks || []).map((disk, index) => ({ id: index, mount: disk.mount || `磁盘 ${index + 1}`, usage: <UsageValue value={disk.usage_percent} />, free: formatBytes(disk.free_bytes), total: formatBytes(disk.total_bytes) }));
  const networkRows = (latest?.network || []).map((item, index) => ({
    id: item.interface_index_value ?? item.interface_index ?? index,
    name: item.name || `网卡 ${index + 1}`,
    mac: item.mac_address || '—',
    ips: item.ip_addresses?.length ? item.ip_addresses.join('、') : '—',
    receive: item.receive_bytes_per_second == null ? '—' : `${formatBytes(item.receive_bytes_per_second)}/s`,
    send: item.send_bytes_per_second == null ? '—' : `${formatBytes(item.send_bytes_per_second)}/s`,
    link: item.link_speed_bps_value != null ? `${(item.link_speed_bps_value / 1_000_000).toLocaleString()} Mbps` : '—',
  }));
  const batteryState = latest?.battery ? (({ charging: '充电中', discharging: '放电中', idle: '未充放电' })[latest.battery.state] || '状态未采集') : '未检测到电池数据';
  const summary = latest ? [
    { name: 'CPU 使用率', value: <UsageValue value={latest.cpu?.usage_percent} />, hint: `${latest.cpu?.logical_cores || '—'} 个逻辑核心` },
    { name: '内存使用率', value: <UsageValue value={latest.memory?.usage_percent} />, hint: `${formatBytes(latest.memory?.used_bytes)} / ${formatBytes(latest.memory?.total_bytes)}` },
    { name: '最近网络', value: latest.wifi?.ssid || (networkRows.length ? `${networkRows.length} 个网卡` : '未识别'), hint: latest.wifi?.signal_percent == null ? (latest.wifi ? 'Wi-Fi 信号未采集' : '无 Wi-Fi 连接数据') : <>Wi‑Fi 信号 <SignalValue value={latest.wifi.signal_percent} /></> },
    { name: '电源状态', value: latest.battery?.charge_percent == null ? batteryState : formatPercent(latest.battery.charge_percent), hint: latest.battery?.charge_percent == null ? '台式机通常不提供电池数据' : batteryState },
  ] : [];
  const points = React.useCallback((field, summaryKey) => {
    const cutoff = range === 'recent' ? Date.now() - 3600000 : range === 'hours6' ? Date.now() - 21600000 : -Infinity;
    const liveTimes = new Set(samples.map((row) => new Date(row.payload?.collected_at).getTime()).filter(Number.isFinite));
    const buffered = backfill.filter((row) => !liveTimes.has(new Date(row.collected_at).getTime())).map((row) => ({ time: row.collected_at, value: row[summaryKey] }));
    return thinPoints([...samples.map((row) => ({ time: row.payload?.collected_at || row.received_at, value: field(row.payload) })), ...buffered].filter((v) => new Date(v.time).getTime() >= cutoff).sort((a, b) => new Date(a.time).getTime() - new Date(b.time).getTime()));
  }, [samples, backfill, range]);
  const cpuSeries = React.useMemo(() => [
    { name: 'CPU', color: '#6bbcff', values: points((p) => p.cpu?.usage_percent, 'cpu_percent') },
    { name: '内存', color: '#a78bfa', values: points((p) => p.memory?.usage_percent, 'memory_percent') },
  ], [points]);
  const diskIoSeries = React.useMemo(() => {
    const cutoff = range === 'recent' ? Date.now() - 3600000 : range === 'hours6' ? Date.now() - 21600000 : -Infinity;
    return [ ['读取', 'read_bytes_per_second', '#6bbcff'], ['写入', 'write_bytes_per_second', '#a78bfa'] ].map(([name, key, color]) => ({
      name, color, values: thinPoints(samples.map((row) => ({ time: row.payload?.collected_at || row.received_at, value: row.payload?.disk_io?.[key] == null ? null : row.payload.disk_io[key] / (1024 * 1024) })).filter((row) => new Date(row.time).getTime() >= cutoff)),
    }));
  }, [samples, range]);
  const networkSeries = React.useMemo(() => {
    const cutoff = range === 'recent' ? Date.now() - 3600000 : range === 'hours6' ? Date.now() - 21600000 : -Infinity;
    return [['接收', 'receive_bytes_per_second', '#6bbcff'], ['发送', 'send_bytes_per_second', '#a78bfa']].map(([name, key, color]) => ({ name, color, values: thinPoints(samples.map((row) => {
      const interfaces = row.payload?.network;
      const values = Array.isArray(interfaces) ? interfaces.map((item) => item[key]).filter((value) => value != null && Number.isFinite(Number(value)) && Number(value) >= 0) : [];
      return { time: row.payload?.collected_at || row.received_at, value: values.length ? values.reduce((sum, value) => sum + Number(value), 0) / (1024 * 1024) : null };
    }).filter((row) => new Date(row.time).getTime() >= cutoff)) }));
  }, [samples, range]);
  return (
    <>
      <div className="card-toolbar telemetry-toolbar">
        <div>
          <SectionTitle>实时状态</SectionTitle>
          <Text type="secondary">最近一次采集的资源状态；历史范围仅影响下方趋势和明细。</Text>
        </div>
        <Select value={range} onChange={setRange} options={rangeOptions} />
      </div>
      {latest && <Alert type={stale ? 'warning' : 'info'} showIcon title={stale ? '显示最近一次采样，数据可能已过期' : '显示最近一次采样'} description={`采样时间：${humanTime(sampledAt)}；服务端接收：${humanTime(latestSample?.received_at)}${interval > 0 ? `；采样间隔：${interval} 秒` : ''}`} />}
      {latest ? (
        <div className="telemetry-summary">
          {summary.map((row) => (
            <Card className="telemetry-stat" key={row.name}>
              <Text type="secondary">{row.name}</Text>
              <div className="stat-value">{row.value}</div>
              <Text type="secondary">{row.hint}</Text>
            </Card>
          ))}
        </div>
      ) : <Empty title="暂无实时状态" description="设备上报遥测后会在这里显示。" />}
      {latest && <InfoCard title="最近采样详情" column={3} items={[
        ['CPU 温度', latest.temperatures?.cpu_celsius == null ? '—' : `${latest.temperatures.cpu_celsius} °C`],
        ['显卡温度', latest.temperatures?.gpu_celsius == null ? '—' : `${latest.temperatures.gpu_celsius} °C`],
        ['磁盘最高温度', latest.temperatures?.disk_celsius == null ? '—' : `${latest.temperatures.disk_celsius} °C`],
        ['可用内存', formatBytes(latest.memory?.available_bytes)],
        ['充电功率', latest.battery?.charge_power_w == null ? '—' : `${latest.battery.charge_power_w} W`],
        ['放电功率', latest.battery?.discharge_power_w == null ? '—' : `${latest.battery.discharge_power_w} W`],
        ['Wi-Fi 信道', latest.wifi?.channel ?? '—'],
        ['Wi-Fi 频率', latest.wifi?.frequency_mhz == null ? '—' : `${latest.wifi.frequency_mhz} MHz`],
        ['Wi-Fi 接收 / 发送速率', latest.wifi ? `${latest.wifi.receive_mbps ?? '—'} / ${latest.wifi.transmit_mbps ?? '—'} Mbps` : '—'],
      ]} />}
      <LineChart title="CPU 与内存使用率" series={cpuSeries} unit="%" max={100} empty="当前范围暂无使用率历史" />
      {backfill.length > 0 && <Text type="secondary">历史包含断网后补传的 CPU 与内存摘要；其他指标以实际采集记录为准。</Text>}
      <LineChart title="物理磁盘总吞吐量" series={diskIoSeries} unit=" MiB/s" empty="暂无磁盘 I/O 数据（旧版节点或系统计数器不可用）" />
      <LineChart title="网络接口总速率" series={networkSeries} unit=" MiB/s" empty="暂无网络速率历史" />
      <Text type="secondary">网络速率为采样时各上报接口之和，可能包含虚拟网卡。</Text>
      <div className="hardware-two-col">
        <RecordsTable title={`显卡状态 · ${gpuRows.length} 块`} columns={[{ title: '显卡', dataIndex: 'name' }, { title: '使用率', dataIndex: 'usage' }, { title: '温度', dataIndex: 'temperature' }]} records={gpuRows} empty="暂无显卡实时数据" />
        <RecordsTable title={`磁盘空间 · ${diskRows.length} 个分区`} columns={[{ title: '分区', dataIndex: 'mount' }, { title: '已用', dataIndex: 'usage' }, { title: '剩余空间', dataIndex: 'free' }, { title: '总容量', dataIndex: 'total' }]} records={diskRows} empty="暂无磁盘实时数据" />
      </div>
      <RecordsTable title={`网络接口状态 · ${networkRows.length} 个`} columns={[{ title: '网卡', dataIndex: 'name' }, { title: 'MAC 地址', dataIndex: 'mac' }, { title: 'IP 地址', dataIndex: 'ips' }, { title: '下载速率', dataIndex: 'receive' }, { title: '上传速率', dataIndex: 'send' }, { title: '链路速率', dataIndex: 'link' }]} records={networkRows} empty="暂无实时网络接口数据" />
    </>
  );
}

export function NetworkView({ data, period, setPeriod, loading = false }: any) {
  const options = [{ value: 'point', label: '点' }, { value: 'day', label: '天' }, { value: 'week', label: '周' }, { value: 'month', label: '月' }];
  const pings = data?.pings || [];
  const targets = ['server', 'gateway', 'internet'];
  const names = { server: '服务器', gateway: '默认网关', internet: 'news.qq.com' };
  const colors = { server: '#6bbcff', gateway: '#51d0a3', internet: '#ffb86b' };
  const dashes = { server: undefined, gateway: '8 5', internet: '2 4' };
  // 服务端以 NULL 表示无法估算该采样间隔的流量。保留空值，不能误画成 0 流量。
  const traffic = (data?.samples || []).map((sample) => ({
    time: sample.observed_at,
    receive: sample.received_bytes != null && Number.isFinite(Number(sample.received_bytes)) && Number(sample.received_bytes) >= 0 ? Number(sample.received_bytes) : null,
    send: sample.sent_bytes != null && Number.isFinite(Number(sample.sent_bytes)) && Number(sample.sent_bytes) >= 0 ? Number(sample.sent_bytes) : null,
  }));
  const wifi = data?.wifi || [];
  const pingSummary = targets.map((target) => {
    const samples = pings.filter((item) => item.target === target && typeof item.success === 'boolean');
    const successful = samples.filter((item) => item.success).length;
    return { target, count: samples.length, successful };
  });
  const latencyLines = targets.map((target) => ({ name: names[target], dash: dashes[target], values: thinPoints(pings.filter((item) => item.target === target).map((item) => ({ time: item.observed_at, value: item.success && item.latency_ms != null && Number.isFinite(Number(item.latency_ms)) && Number(item.latency_ms) >= 0 ? Number(item.latency_ms) : null }))), color: colors[target] }));
  const wifiRateLines = [{ name: '接收', color: '#6bbcff', values: thinPoints(wifi.filter((v) => v.receive_mbps != null).map((v) => ({ time: v.observed_at, value: v.receive_mbps }))) }, { name: '发送', color: '#ffb86b', values: thinPoints(wifi.filter((v) => v.transmit_mbps != null).map((v) => ({ time: v.observed_at, value: v.transmit_mbps }))) }];
  const trafficLines = [
    { name: '下载', color: '#6bbcff', values: thinPoints(traffic.map((item) => ({ time: item.time, value: item.receive == null ? null : item.receive / (1024 * 1024) }))) },
    { name: '上传', color: '#a78bfa', values: thinPoints(traffic.map((item) => ({ time: item.time, value: item.send == null ? null : item.send / (1024 * 1024) }))) },
  ];
  const totalReceived = traffic.reduce((sum, item) => sum + (item.receive ?? 0), 0);
  const totalSent = traffic.reduce((sum, item) => sum + (item.send ?? 0), 0);
  const incompleteTrafficIntervals = traffic.filter((item) => item.receive == null || item.send == null).length;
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
          <Stat label="Wi-Fi 采样" value={`${wifi.length} 条`} tone="orange" />
        </div>
        <LineChart title="采样区间流量" series={trafficLines} unit=" MB" empty="当前时段暂无网络流量采样" />
        <Text type="secondary">流量按客户端上报速率与实际采样间隔估算；{trafficHint}。</Text>
        <LineChart title="Wi-Fi 信号强度" points={thinPoints(wifi.filter((v) => v.signal_percent != null).map((v) => ({ time: v.observed_at, value: v.signal_percent })))} unit="%" color="#51d0a3" max={100} empty="当前时段暂无 Wi-Fi 历史数据" />
        <LineChart title="Wi-Fi 链路速率" series={wifiRateLines} unit=" Mbps" empty="当前时段暂无 Wi-Fi 速率数据" />
        <SectionTitle>Ping 成功率</SectionTitle>
        <Text type="secondary">按当前时间范围内的采样计算；无采样时不计算成功率。</Text>
        <div className="network-summary-grid">{pingSummary.map(({ target, count, successful }) => <Stat key={target} label={`${names[target]} · ${count ? `${successful} / ${count} 次成功` : '暂无采样'}`} value={count ? `${(successful * 100 / count).toFixed(1)}%` : '—'} />)}</div>
        <LineChart title="Ping 延迟" series={latencyLines} unit=" ms" empty="当前时段暂无 Ping 延迟数据" />
        <Text type="secondary">失败或没有延迟值的采样显示为空档，不计为 0 ms。</Text>
      </Spin>
    </>
  );
}
