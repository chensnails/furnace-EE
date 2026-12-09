// 后端接口:类型和 Rust 那边一一对应(crates/hwinfo/src/model.rs、crates/bench/src/model.rs、
// app/src-tauri/src/commands.rs)。读不到的字段是 null,界面显示"未知"。

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

// ---------------------------------------------------------------- 硬件配置

export interface Cache {
  level: number;
  /** 数据 / 指令 / 统一 */
  kind: string;
  size_kb: number;
  count: number;
}

export interface Cpu {
  name: string | null;
  vendor: string | null;
  cores: number | null;
  threads: number | null;
  base_mhz: number | null;
  max_mhz: number | null;
  caches: Cache[];
  features: string[];
  socket: string | null;
}

export interface Motherboard {
  manufacturer: string | null;
  product: string | null;
  bios_vendor: string | null;
  bios_version: string | null;
  bios_date: string | null;
}

export interface MemoryModule {
  slot: string | null;
  capacity_bytes: number | null;
  kind: string | null;
  /** 标称速率 MT/s */
  rated_mts: number | null;
  /** 当前运行速率 MT/s */
  configured_mts: number | null;
  manufacturer: string | null;
  part_number: string | null;
}

export interface Memory {
  total_bytes: number | null;
  /** 推测值,如"双通道" */
  channels: string | null;
  modules: MemoryModule[];
}

export interface Gpu {
  name: string | null;
  vendor: string | null;
  vram_bytes: number | null;
  driver_version: string | null;
  driver_date: string | null;
}

export interface PartitionSpace {
  letter: string;
  total_bytes: number;
  free_bytes: number;
}

/** 硬盘健康数据:NVMe 日志页 / SATA SMART 属性;读不到的项为 null */
export interface DiskHealth {
  source?: string | null;
  power_on_hours?: number | null;
  power_cycles?: number | null;
  written_bytes?: number | null;
  read_bytes?: number | null;
  life_left_percent?: number | null;
  unsafe_shutdowns?: number | null;
  media_errors?: number | null;
  critical_warning?: number | null;
  reallocated_sectors?: number | null;
  pending_sectors?: number | null;
  uncorrectable_sectors?: number | null;
  temperature_celsius?: number | null;
}

export interface Disk {
  model: string | null;
  size_bytes: number | null;
  /** SSD / HDD */
  media: string | null;
  /** NVMe / SATA / USB ... */
  bus: string | null;
  /** 健康 / 警告 / 异常 */
  health: string | null;
  /** 如 ["C:", "D:"] */
  letters: string[];
  /** 各分区已用/总空间;旧快照可能没有该字段 */
  partitions?: PartitionSpace[];
  /** NVMe 直接可读;SATA 需管理员权限;旧快照可能没有该字段 */
  health_detail?: DiskHealth | null;
}

export interface Display {
  name: string | null;
  manufacturer: string | null;
  width: number | null;
  height: number | null;
  refresh_hz: number | null;
  diagonal_inch: number | null;
  primary: boolean;
  /** EDID 生产日期,如 `2023 年第 12 周`;旧快照可能没有该字段 */
  manufactured?: string | null;
}

export interface Os {
  name: string | null;
  display_version: string | null;
  build: string | null;
  install_date: string | null;
  arch: string | null;
  hostname: string | null;
}

export interface InstalledProgram {
  name: string | null;
  version: string | null;
  publisher: string | null;
  installed_on: string | null;
}

export interface WindowsHotfix {
  id: string | null;
  description: string | null;
  installed_on: string | null;
}

export interface Battery {
  name: string | null;
  design_mwh: number | null;
  full_mwh: number | null;
  wear_percent: number | null;
  /** charging / discharging / idle；旧快照可能没有该字段 */
  state?: string | null;
  /** 当前充电功率 W；未在充电或旧快照为 null */
  charge_power_w?: number | null;
  /** 当前放电功率 W；未在放电或旧快照为 null */
  discharge_power_w?: number | null;
}

/** 整机型号;组装机为 null */
export interface Computer {
  manufacturer: string | null;
  model: string | null;
}

/** 物理网卡(不含虚拟网卡);配置收集端后随完整配置同步 */
export interface NetAdapter {
  name: string | null;
  connected: boolean;
  /** 当前连接速率 Mbps,没连上为 null */
  speed_mbps: number | null;
  mac_address: string | null;
  ip_addresses: string[];
  wifi: WifiInfo | null;
}

export interface WifiInfo {
  ssid: string | null;
  channel: number | null;
  /** 当前信道中心频率 MHz */
  frequency_mhz: number | null;
  signal_percent: number | null;
  rx_mbps: number | null;
  tx_mbps: number | null;
}

/** 声卡(不含虚拟声卡) */
export interface AudioDevice {
  name: string | null;
}

export interface CollectError {
  section: string;
  message: string;
}

export interface HardwareInfo {
  /** 品牌机、笔记本才有;组装机为 null */
  computer: Computer | null;
  cpu: Cpu | null;
  motherboard: Motherboard | null;
  memory: Memory | null;
  gpus: Gpu[];
  disks: Disk[];
  displays: Display[];
  network: NetAdapter[];
  audio: AudioDevice[];
  os: Os | null;
  installed_programs: InstalledProgram[];
  hotfixes: WindowsHotfix[];
  /** 台式机为 null */
  battery: Battery | null;
  errors: CollectError[];
  collected_at: string;
  elapsed_ms: number;
}

// ---------------------------------------------------------------- 设备标识

export interface DeviceSerial {
  name: string | null;
  serial: string | null;
}

export interface SerialInfo {
  computer: DeviceSerial | null;
  motherboard: DeviceSerial | null;
  bios: DeviceSerial | null;
  disks: DeviceSerial[];
  memory: DeviceSerial[];
  displays: DeviceSerial[];
  errors: CollectError[];
  collected_at: string;
  elapsed_ms: number;
}

// ---------------------------------------------------------------- 跑分

export type Category = "cpu" | "memory" | "disk" | "gpu";

export const CATEGORY_NAMES: Record<Category, string> = {
  cpu: "处理器",
  memory: "内存",
  disk: "硬盘",
  gpu: "显卡",
};

export interface BenchOptions {
  categories: Category[];
  /** 盘根目录,如 "D:\\";null = 系统盘 */
  disk_dir: string | null;
  /** 测试文件大小 MiB:256 / 1024 / 4096 */
  disk_size_mb: number;
  /** list_gpus_for_bench 里的 index;null = 默认独显 */
  gpu_index: number | null;
  quick: boolean;
}

export interface SubResult {
  id: string;
  name: string;
  value: number;
  unit: string;
  lower_is_better: boolean;
  /** 3 轮原始值 */
  rounds: number[];
}

export interface CategoryResult {
  category: Category;
  name: string;
  /** 已测完的子项。跳过的大项也可能带着跳过前测完的那几项 */
  subtests: SubResult[];
  /** 跳过原因;不为 null 时 subtests 可能为空(整项跳过),也可能有一部分(中途跳过) */
  skipped: string | null;
  detail: string | null;
}

export interface Progress {
  category: Category;
  stage: string;
  /** 整体进度 0~1 */
  fraction: number;
  /** 刚跑完的子项 */
  finished: SubResult | null;
}

export interface MachineSummary {
  cpu: string | null;
  gpu: string | null;
  memory: string | null;
  disk: string | null;
  os: string | null;
}

export interface BenchRecord {
  id: string;
  app_version: string;
  /** 测试方法版本;不同版本的结果不能直接比 */
  bench_version: number;
  started_at: string;
  finished_at: string;
  machine: MachineSummary;
  /** 各项实测值。不折算分数、不汇总总分:单位各不相同,加在一起没有意义 */
  categories: CategoryResult[];
  warnings: string[];
}

export type BenchDone =
  /** save_error 不为 null:跑完了但没存进历史(磁盘满、权限等),结果照样显示 */
  | { status: "finished"; record: BenchRecord; save_error: string | null }
  | { status: "cancelled" }
  | { status: "failed"; message: string };

export interface Volume {
  root: string;
  label: string | null;
  free_bytes: number;
  total_bytes: number;
  is_system: boolean;
}

export interface GpuAdapter {
  index: number;
  name: string;
  /** 独立显卡 / 集成显卡 / 虚拟显卡 / 其他 */
  kind: string;
  discrete: boolean;
}

export type UploadState = "disabled" | "idle" | "uploading" | "success" | "error";

export interface UploadStatus {
  configured: boolean;
  state: UploadState;
  message: string;
  config_path: string | null;
  server_url: string | null;
  client_id: string | null;
  last_upload_at: string | null;
  snapshot_id: number | null;
  change_count: number | null;
}

/** 关于页用 */
export interface AgentStatus {
  installed: boolean;
  running: boolean;
}

export interface AppInfo {
  version: string;
  edition: "portable" | "installed";
  /** 当前派生版项目主页,如 https://github.com/chensnails/furnace-EE */
  repository: string;
  /** 历史记录存放目录 */
  data_dir: string | null;
  /** 当前进程是否以管理员权限运行 */
  elevated: boolean;
  /** 同步配置与运行状态 */
  agent: AgentStatus;
}

// ---------------------------------------------------------------- 更新检查

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  published_at: string | null;
  notes: string | null;
  asset_name: string | null;
  asset_size: number | null;
}

// ---------------------------------------------------------------- 命令

export const api = {
  getHardwareInfo: () => invoke<HardwareInfo>("get_hardware_info"),
  /** 默认开启的本机设备标识采集,独立于普通硬件配置 */
  getSerialInfo: () => invoke<SerialInfo>("get_serial_info"),
  uploadStatus: () => invoke<UploadStatus>("upload_status"),
  /** 配置了 furnace-upload.json 时,同步普通配置和设备标识 */
  uploadInventory: (info: HardwareInfo, serials: SerialInfo) =>
    invoke<UploadStatus>("upload_inventory", { hardware: info, serials }),
  /** 一键复制用的纯文本配置单 */
  hardwareText: (info: HardwareInfo) => invoke<string>("hardware_text", { info }),
  listDisks: () => invoke<Volume[]>("list_disks_for_bench"),
  listGpus: () => invoke<GpuAdapter[]>("list_gpus_for_bench"),
  /** 跑分前提示(没插电、后台占用高),约 0.5 秒 */
  precheck: () => invoke<string[]>("precheck"),
  startBenchmark: (options: BenchOptions) => invoke<void>("start_benchmark", { options }),
  cancelBenchmark: () => invoke<void>("cancel_benchmark"),
  listHistory: () => invoke<BenchRecord[]>("list_history"),
  deleteHistory: (id: string) => invoke<void>("delete_history", { id }),
  /** 导出到"下载"文件夹,返回文件路径。直接传记录本身,没存进历史的结果也能导出 */
  exportJson: (record: BenchRecord) => invoke<string>("export_json", { record }),
  /** 导出本机设备标识到"下载"文件夹,返回文件路径 */
  exportSerialJson: (info: SerialInfo) => invoke<string>("export_serial_json", { info }),
  /** pngBase64 可以带 "data:image/png;base64," 前缀 */
  exportPng: (id: string, pngBase64: string) => invoke<string>("export_png", { id, pngBase64 }),
  /** 在资源管理器里选中文件;只接受导出目录里、本程序导出的文件 */
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),
  /** 后端现在有没有跑分在进行(界面刷新后用来接回进行中的跑分) */
  benchStatus: () => invoke<{ running: boolean }>("bench_status"),
  /**
   * 用浏览器打开显卡厂商的官方驱动下载页。vendor 就是 Gpu.vendor,
   * 支持 "NVIDIA" / "AMD" / "Intel",别的厂商返回错误。地址写死在后端,由系统浏览器打开
   */
  openDriverPage: (vendor: string) => invoke<void>("open_driver_page", { vendor }),
  appInfo: () => invoke<AppInfo>("app_info"),
  autostartEnabled: () => invoke<boolean>("autostart_enabled"),
  setAutostart: (enabled: boolean) => invoke<boolean>("set_autostart", { enabled }),
  /** 用浏览器打开项目主页(后端写死的地址) */
  openRepository: () => invoke<void>("open_repository"),
  /** 在资源管理器里打开历史记录目录 */
  openDataDir: () => invoke<void>("open_data_dir"),
  /** 从 GitHub Releases 检查并准备更新。 */
  checkUpdate: () => invoke<UpdateInfo>("check_update"),
  prepareUpdate: () => invoke<string>("prepare_update"),
  installUpdate: () => invoke<void>("install_update"),
  /** 在浏览器打开发布页，由用户下载后手工覆盖 */
  openReleasePage: () => invoke<void>("open_release_page"),
};

export function onBenchProgress(cb: (p: Progress) => void): Promise<UnlistenFn> {
  return listen<Progress>("bench://progress", (e) => cb(e.payload));
}

export function onBenchDone(cb: (d: BenchDone) => void): Promise<UnlistenFn> {
  return listen<BenchDone>("bench://done", (e) => cb(e.payload));
}
