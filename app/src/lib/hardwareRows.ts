// 把 HardwareInfo 摊成"分类 → 条目组 → 名称/值"三层,配置详情页按它画表格、按行复制

import type { Disk, Gpu, HardwareInfo, WifiInfo } from "./api";
import {
  UNKNOWN,
  fmtBinary,
  fmtCache,
  fmtCoresThreads,
  fmtDecimal,
  fmtInch,
  fmtLink,
  fmtMbps,
  fmtMhz,
  fmtMts,
  fmtVram,
  mapOr,
  orUnknown,
} from "./format";

export interface Row {
  label: string;
  /** 多行值用 \n 分隔,复制时换成逗号 */
  value: string;
}

export interface Group {
  title?: string;
  badge?: string;
  /** 显卡组:能打开官网驱动下载页的厂商 */
  driverVendor?: string;
  rows: Row[];
}

/** 后端 open_driver_page 认的厂商(值和 Gpu.vendor 一样) */
const DRIVER_VENDORS = ["NVIDIA", "AMD", "Intel"];

/** 这块显卡能不能一键打开官网驱动页;能就返回厂商名 */
export function driverVendor(g: Gpu): string | undefined {
  return g.vendor != null && DRIVER_VENDORS.includes(g.vendor) ? g.vendor : undefined;
}

export type SectionKey =
  | "computer"
  | "cpu"
  | "board"
  | "memory"
  | "gpu"
  | "disk"
  | "display"
  | "net"
  | "audio"
  | "os"
  | "programs"
  | "updates"
  | "battery";

export interface Section {
  key: SectionKey;
  /** 也是后端 errors.section 的名字 */
  title: string;
  groups: Group[];
  /** 没有条目时的说明(如"无电池") */
  empty?: string;
  errors: string[];
}

function row(label: string, value: string | null | undefined): Row {
  return { label, value: orUnknown(value) };
}

export function rowCopyText(r: Row): string {
  return `${r.label}:${r.value.split("\n").join(",")}`;
}

function wifiChannel(wifi: WifiInfo): string | null {
  const parts: string[] = [];
  if (wifi.channel != null) parts.push(`信道 ${wifi.channel}`);
  if (wifi.frequency_mhz != null) {
    parts.push(`${wifi.frequency_mhz} MHz`);
    const band = wifiBand(wifi.frequency_mhz);
    if (band) parts.push(band);
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

function wifiBand(mhz: number): string | null {
  if (mhz >= 2400 && mhz <= 2500) return "2.4 GHz";
  if (mhz >= 4900 && mhz <= 5900) return "5 GHz";
  if (mhz >= 5925 && mhz <= 7125) return "6 GHz";
  return null;
}

function wifiRates(wifi: WifiInfo): string | null {
  const parts: string[] = [];
  if (wifi.rx_mbps != null) parts.push(`接收 ${fmtMbps(wifi.rx_mbps)}`);
  if (wifi.tx_mbps != null) parts.push(`发送 ${fmtMbps(wifi.tx_mbps)}`);
  return parts.length > 0 ? parts.join(" · ") : null;
}

/**
 * 磁盘展示口径与服务器 Dashboard 保持一致：
 * 容量用厂商标称的十进制单位，已用空间汇总所有读到的分区。
 */
function diskUsedSpace(disk: Disk): string | null {
  const partitions = disk.partitions || [];
  if (partitions.length === 0) return null;
  let total = 0;
  let free = 0;
  for (const partition of partitions) {
    const partitionTotal = Number(partition.total_bytes);
    const partitionFree = Number(partition.free_bytes);
    if (!Number.isFinite(partitionTotal) || !Number.isFinite(partitionFree)) continue;
    total += partitionTotal;
    free += partitionFree;
  }
  if (total <= 0) return null;
  const used = Math.max(0, total - free);
  return `${fmtDecimal(used)} / ${fmtDecimal(total)} · ${Math.round((used / total) * 100)}%`;
}

/** 分区明细：与服务器磁盘卡片的分区表同一口径。 */
function diskPartitionRows(disk: Disk): Row[] {
  return (disk.partitions || []).map((partition) => {
    const total = Number(partition.total_bytes);
    const free = Number(partition.free_bytes);
    if (!Number.isFinite(total) || total <= 0 || !Number.isFinite(free)) {
      return row(`分区 ${partition.letter}`, null);
    }
    const used = Math.max(0, total - free);
    return row(`分区 ${partition.letter}`, `${fmtDecimal(used)} / ${fmtDecimal(total)} · ${Math.round((used / total) * 100)}%`);
  });
}

/** 后端字段可能是 null;挡掉非数字,避免把"未知"显示成 0。 */
function healthNumber(value: number | null | undefined): number | null {
  if (value == null) return null;
  const number = Number(value);
  return Number.isFinite(number) ? number : null;
}

/** 硬盘健康字段：NVMe 日志与 SATA SMART 属性共用同一套展示口径。 */
function diskHealthRows(disk: Disk): Row[] {
  const health = disk.health_detail;
  if (!health) return [];
  const rows: Row[] = [];
  const value = (label: string, number: number | null, suffix = "") => {
    if (number != null) rows.push(row(label, `${number}${suffix}`));
  };
  value("剩余寿命", healthNumber(health.life_left_percent), "%");
  value("通电时间", healthNumber(health.power_on_hours), " 小时");
  value("通电次数", healthNumber(health.power_cycles), " 次");
  const written = healthNumber(health.written_bytes);
  if (written != null) rows.push(row("累计写入", fmtDecimal(written)));
  const read = healthNumber(health.read_bytes);
  if (read != null) rows.push(row("累计读取", fmtDecimal(read)));
  value("异常断电", healthNumber(health.unsafe_shutdowns), " 次");
  value("数据错误", healthNumber(health.media_errors), " 次");
  value("严重警告", healthNumber(health.critical_warning));
  value("重映射扇区", healthNumber(health.reallocated_sectors), " 个");
  value("待映射扇区", healthNumber(health.pending_sectors), " 个");
  value("无法校正扇区", healthNumber(health.uncorrectable_sectors), " 个");
  value("当前温度", healthNumber(health.temperature_celsius), " °C");
  if (health.source) rows.push(row("健康来源", health.source));
  return rows;
}

export function buildSections(info: HardwareInfo): Section[] {
  const errorsOf = (title: string) =>
    info.errors.filter((e) => e.section === title || e.section === "全部").map((e) => e.message);

  const cpu = info.cpu;
  const board = info.motherboard;
  const mem = info.memory;
  const os = info.os;
  const bat = info.battery;

  const sections: Section[] = [
    {
      key: "cpu",
      title: "处理器",
      errors: errorsOf("处理器"),
      groups: [
        {
          rows: [
            row("型号", cpu?.name),
            row("厂商", cpu?.vendor),
            row("核心 / 线程", cpu ? fmtCoresThreads(cpu.cores, cpu.threads) : null),
            row("基础频率", mapOr(cpu?.base_mhz, fmtMhz)),
            row("最大频率", mapOr(cpu?.max_mhz, fmtMhz)),
            row("缓存", cpu && cpu.caches.length > 0 ? cpu.caches.map(fmtCache).join("\n") : null),
            row("指令集", cpu && cpu.features.length > 0 ? cpu.features.join(" ") : null),
            row("插槽", cpu?.socket),
          ],
        },
      ],
    },
    {
      key: "board",
      title: "主板",
      errors: errorsOf("主板"),
      groups: [
        {
          rows: [
            row("厂商", board?.manufacturer),
            row("型号", board?.product),
            row(
              "BIOS",
              board
                ? board.bios_vendor && board.bios_version
                  ? `${board.bios_vendor} ${board.bios_version}`
                  : (board.bios_vendor ?? board.bios_version)
                : null,
            ),
            row("BIOS 日期", board?.bios_date),
          ],
        },
      ],
    },
    {
      key: "memory",
      title: "内存",
      errors: errorsOf("内存"),
      groups: [
        {
          rows: [
            row("总容量", mapOr(mem?.total_bytes, fmtBinary)),
            row("通道", mapOr(mem?.channels, (c) => `${c}(推测)`)),
            row("条数", mem ? `${mem.modules.length} 条` : null),
          ],
        },
        ...(mem?.modules ?? []).map((m, i) => ({
          title: m.slot ?? `第 ${i + 1} 条`,
          rows: [
            row("容量", mapOr(m.capacity_bytes, fmtBinary)),
            row("类型", m.kind),
            row("运行速率", mapOr(m.configured_mts, fmtMts)),
            row("标称速率", mapOr(m.rated_mts, fmtMts)),
            row("厂商", m.manufacturer),
            row("型号", m.part_number),
          ],
        })),
      ],
    },
    {
      key: "gpu",
      title: "显卡",
      errors: errorsOf("显卡"),
      empty: info.gpus.length === 0 ? "没有读到显卡" : undefined,
      groups: info.gpus.map((g) => ({
        title: orUnknown(g.name),
        driverVendor: driverVendor(g),
        rows: [
          row("型号", g.name),
          row("厂商", g.vendor),
          row("显存", mapOr(g.vram_bytes, fmtVram)),
          row("驱动版本", g.driver_version),
          row("驱动日期", g.driver_date),
        ],
      })),
    },
    {
      key: "disk",
      title: "硬盘",
      errors: errorsOf("硬盘"),
      empty: info.disks.length === 0 ? "没有读到硬盘" : undefined,
      groups: info.disks.map((d) => ({
        title: orUnknown(d.model),
        badge: d.letters.length > 0 ? d.letters.join(" ") : undefined,
        rows: [
          row("型号", d.model),
          row("容量", mapOr(d.size_bytes, fmtDecimal)),
          row("已用空间", diskUsedSpace(d)),
          row("介质", d.media),
          row("接口", d.bus),
          row("健康", d.health),
          row("盘符", d.letters.length > 0 ? d.letters.join(" ") : null),
          ...diskPartitionRows(d),
          ...diskHealthRows(d),
        ],
      })),
    },
    {
      key: "display",
      title: "显示器",
      errors: errorsOf("显示器"),
      empty: info.displays.length === 0 ? "没有读到显示器" : undefined,
      groups: info.displays.map((d) => ({
        title: orUnknown(d.name),
        badge: d.primary ? "主显示器" : undefined,
        rows: [
          row("显示器", d.name),
          row("PnP 标识", d.pnp_id ?? d.manufacturer),
          row("序列号", d.serial),
          row("生产日期", d.manufactured),
          row("分辨率", d.width && d.height ? `${d.width} × ${d.height}` : null),
          row(
            "原生分辨率",
            d.native_width && d.native_height ? `${d.native_width} × ${d.native_height}` : null,
          ),
          row("刷新率", Number(d.refresh_hz) > 0 ? `${d.refresh_hz} Hz` : null),
          row("尺寸", d.diagonal_inch != null && Number(d.diagonal_inch) > 0 ? fmtInch(d.diagonal_inch) : null),
          row(
            "面板",
            d.width_mm && d.height_mm ? `${d.width_mm} × ${d.height_mm} mm` : null,
          ),
          row("接口", d.input_type),
          row("EDID", d.edid_version),
          row("伽马", d.gamma != null ? Number(d.gamma).toFixed(1) : null),
          row("主屏", d.primary ? "是" : null),
        ],
      })),
    },
    {
      key: "net",
      title: "网卡",
      errors: errorsOf("网卡"),
      empty: info.network.length === 0 ? "没有读到网卡" : undefined,
      groups: info.network.map((n) => ({
        title: orUnknown(n.name),
        badge: n.connected ? "已连接" : undefined,
        rows: [
          row("名称", n.name),
          row("状态", fmtLink(n.connected, null)),
          row("速率", n.connected ? mapOr(n.speed_mbps, fmtMbps) : "未连接"),
          row("IP 地址", n.ip_addresses.length > 0 ? n.ip_addresses.join("\n") : null),
          row("MAC 地址", n.mac_address),
          ...(n.wifi
            ? [
                row("Wi-Fi", n.wifi.ssid),
                row("Wi-Fi 信道", wifiChannel(n.wifi)),
                row("Wi-Fi 信号", mapOr(n.wifi.signal_percent, (v) => `${v}%`)),
                row("Wi-Fi 速率", wifiRates(n.wifi)),
              ]
            : []),
        ],
      })),
    },
    {
      key: "audio",
      title: "声卡",
      errors: errorsOf("声卡"),
      empty: info.audio.length === 0 ? "没有读到声卡" : undefined,
      groups:
        info.audio.length === 0
          ? []
          : [{ rows: info.audio.map((a, i) => row(info.audio.length > 1 ? `声卡 ${i + 1}` : "名称", a.name)) }],
    },
    {
      key: "os",
      title: "系统",
      errors: errorsOf("系统"),
      groups: [
        {
          rows: [
            row("版本", os?.name),
            row("功能更新", os?.display_version),
            row("内部版本", os?.build),
            row("位数", os?.arch),
            row("主机名", os?.hostname),
            row("安装日期", os?.install_date),
          ],
        },
      ],
    },
  ];

  sections.push(
    {
      key: "programs",
      title: "已安装程序",
      errors: errorsOf("已安装程序"),
      empty: info.installed_programs.length === 0 ? "没有读到已安装程序" : undefined,
      groups: info.installed_programs.map((p) => ({
        title: orUnknown(p.name),
        rows: [
          row("版本", p.version),
          row("厂商", p.publisher),
          row("安装日期", p.installed_on),
        ],
      })),
    },
    {
      key: "updates",
      title: "系统更新",
      errors: errorsOf("系统更新"),
      empty: info.hotfixes.length === 0 ? "没有读到更新补丁" : undefined,
      groups: info.hotfixes.map((patch) => ({
        title: orUnknown(patch.id),
        rows: [row("说明", patch.description), row("安装日期", patch.installed_on)],
      })),
    },
  );

  // 整机型号只有品牌机、笔记本才有,放最前面
  const pc = info.computer;
  if (pc != null) {
    sections.unshift({
      key: "computer",
      title: "整机",
      errors: errorsOf("整机"),
      groups: [{ rows: [row("厂商", pc.manufacturer), row("型号", pc.model)] }],
    });
  }

  const batteryErrors = errorsOf("电池");
  sections.push({
    key: "battery",
    title: "电池",
    errors: batteryErrors,
    // 读取失败时电池也是 null,这时不能说"台式机"
    empty: bat == null ? (batteryErrors.length > 0 ? UNKNOWN : "无电池(台式机)") : undefined,
    groups:
      bat == null
        ? []
        : [
            {
              rows: [
                row("名称", bat.name),
                row("设计容量", mapOr(bat.design_mwh, (v) => `${v} mWh`)),
                row("满充容量", mapOr(bat.full_mwh, (v) => `${v} mWh`)),
                row("损耗", mapOr(bat.wear_percent, (v) => `${v.toFixed(1)}%`)),
                row(
                  "状态",
                  bat.state === "charging"
                    ? "充电中"
                    : bat.state === "discharging"
                      ? "放电中"
                      : bat.state === "idle"
                        ? "未充放电"
                        : null,
                ),
                row("充电功率", mapOr(bat.charge_power_w, (v) => `${v.toFixed(1)} W`)),
                row("放电功率", mapOr(bat.discharge_power_w, (v) => `${v.toFixed(1)} W`)),
              ],
            },
          ],
  });

  return sections;
}
