//! 数据模型。所有"可能读不到"的字段都是 `Option`,读不到就是 `None`,界面上显示"未知"。

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct HardwareInfo {
    /// 整机型号(品牌机、笔记本才有意义;组装机通常是占位符,为 None)
    #[serde(default)]
    pub computer: Option<Computer>,
    // 以下字段都可能因版本更早而缺失，补默认值保证旧快照仍能反序列化
    #[serde(default)]
    pub cpu: Option<Cpu>,
    #[serde(default)]
    pub motherboard: Option<Motherboard>,
    #[serde(default)]
    pub memory: Option<Memory>,
    #[serde(default)]
    pub gpus: Vec<Gpu>,
    #[serde(default)]
    pub disks: Vec<Disk>,
    #[serde(default)]
    pub displays: Vec<Display>,
    /// 物理网卡(不含虚拟网卡)
    #[serde(default)]
    pub network: Vec<NetAdapter>,
    /// 声卡(不含虚拟声卡)
    #[serde(default)]
    pub audio: Vec<AudioDevice>,
    #[serde(default)]
    pub os: Option<Os>,
    /// 已安装程序(注册表 Uninstall 项,不触发 MSI 自修复)
    #[serde(default)]
    pub installed_programs: Vec<InstalledProgram>,
    /// Windows 更新补丁记录
    #[serde(default)]
    pub hotfixes: Vec<WindowsHotfix>,
    /// 台式机没有电池,为 `None`
    #[serde(default)]
    pub battery: Option<Battery>,
    /// 采集失败的项和原因
    #[serde(default)]
    pub errors: Vec<CollectError>,
    /// 按采集项记录结果；旧快照没有此字段时不推断为成功。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collection_status: Vec<CollectionStatus>,
    /// 采集时间(本地时间,`YYYY-MM-DD HH:MM:SS`)
    #[serde(default)]
    pub collected_at: String,
    /// 采集耗时(毫秒)
    #[serde(default)]
    pub elapsed_ms: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CollectError {
    pub section: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CollectionStatus {
    pub section: String,
    /// success / empty / timeout / permission_denied / failed
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[cfg(windows)]
pub(crate) fn collection_status(
    section: &str,
    has_data: bool,
    errors: &[CollectError],
) -> CollectionStatus {
    let error = errors.iter().find(|item| item.section == section);
    let state = match error {
        Some(item) if item.message.contains("超时") => "timeout",
        Some(item)
            if item.message.contains("权限")
                || item.message.to_ascii_lowercase().contains("access denied") =>
        {
            "permission_denied"
        }
        Some(_) => "failed",
        None if has_data => "success",
        None => "empty",
    };
    CollectionStatus {
        section: section.into(),
        state: state.into(),
        detail: error.map(|item| item.message.clone()),
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Computer {
    pub manufacturer: Option<String>,
    pub model: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct NetAdapter {
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface_index: Option<u32>,
    /// 网线插着 / 无线连着
    pub connected: bool,
    /// 当前连接速率(Mbps),没连上为 None
    pub speed_mbps: Option<u64>,
    #[serde(default)]
    pub mac_address: Option<String>,
    #[serde(default)]
    pub ip_addresses: Vec<String>,
    #[serde(default)]
    pub wifi: Option<WifiInfo>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct WifiInfo {
    pub ssid: Option<String>,
    pub channel: Option<u32>,
    /// 当前信道中心频率(MHz)
    pub frequency_mhz: Option<u32>,
    pub signal_percent: Option<u32>,
    /// 接收速率(Mbps)
    pub rx_mbps: Option<f64>,
    /// 发送速率(Mbps)
    pub tx_mbps: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct AudioDevice {
    pub name: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Cpu {
    pub name: Option<String>,
    pub vendor: Option<String>,
    pub cores: Option<u32>,
    pub threads: Option<u32>,
    pub base_mhz: Option<u32>,
    pub max_mhz: Option<u32>,
    pub caches: Vec<Cache>,
    /// 支持的指令集,如 `AVX2`、`AVX-512F`
    pub features: Vec<String>,
    pub socket: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Cache {
    /// 1 / 2 / 3
    pub level: u8,
    /// `数据` / `指令` / `统一`
    pub kind: String,
    /// 单个缓存的大小(KB)
    pub size_kb: u32,
    /// 同样的缓存有几份(比如 L1 每个核心一份)
    pub count: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Motherboard {
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub bios_vendor: Option<String>,
    pub bios_version: Option<String>,
    /// `YYYY-MM-DD`
    pub bios_date: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Memory {
    pub total_bytes: Option<u64>,
    /// 通道推测,如 `双通道`
    pub channels: Option<String>,
    pub modules: Vec<MemoryModule>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MemoryModule {
    pub slot: Option<String>,
    pub capacity_bytes: Option<u64>,
    /// `DDR4` / `DDR5` 等
    pub kind: Option<String>,
    /// 内存条标称(JEDEC)速率,MT/s
    pub rated_mts: Option<u32>,
    /// 当前实际运行速率,MT/s
    pub configured_mts: Option<u32>,
    pub manufacturer: Option<String>,
    pub part_number: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Gpu {
    pub name: Option<String>,
    pub vendor: Option<String>,
    /// 专用显存(取自 DXGI,不受 WMI 4GB 上限影响)
    pub vram_bytes: Option<u64>,
    pub driver_version: Option<String>,
    /// `YYYY-MM-DD`
    pub driver_date: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Disk {
    pub model: Option<String>,
    pub size_bytes: Option<u64>,
    /// `SSD` / `HDD`
    pub media: Option<String>,
    /// `NVMe` / `SATA` / `USB` 等
    pub bus: Option<String>,
    /// `健康` / `警告` / `异常`
    pub health: Option<String>,
    /// 这块盘上的盘符,如 `["C:", "D:"]`
    #[serde(default)]
    pub letters: Vec<String>,
    /// 各分区的已用/总空间(与 `letters` 一一对应,读不到的分区不列)
    #[serde(default)]
    pub partitions: Vec<PartitionSpace>,
    /// 硬盘自己记的健康数据:NVMe 无需额外权限;SATA SSD / 机械盘需要管理员权限
    #[serde(default)]
    pub health_detail: Option<DiskHealth>,
}

impl Disk {
    /// 所有分区合计的(已用, 总)字节数;一个分区都没读到返回 `None`
    pub fn used_space(&self) -> Option<(u64, u64)> {
        if self.partitions.is_empty() {
            return None;
        }
        let total: u64 = self.partitions.iter().map(|p| p.total_bytes).sum();
        let free: u64 = self.partitions.iter().map(|p| p.free_bytes).sum();
        Some((total.saturating_sub(free), total))
    }
}

/// 一个分区的空间
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PartitionSpace {
    pub letter: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

/// 硬盘自己的健康数据:NVMe 来自日志页 02h,SATA SSD / HDD 来自 SMART 属性。
/// 读不到的项一律 `None`,界面显示"—",不能当成 0。`written_bytes` / `read_bytes` 单位字节。
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct DiskHealth {
    /// 数据来源:`NVMe` / `SATA SSD` / `HDD`
    #[serde(default)]
    pub source: Option<String>,
    /// 通电时间(小时)
    #[serde(default)]
    pub power_on_hours: Option<u64>,
    /// 通电次数
    #[serde(default)]
    pub power_cycles: Option<u64>,
    /// 累计写入(字节),只有部分 SSD 提供
    #[serde(default)]
    pub written_bytes: Option<u64>,
    /// 累计读取(字节),只有部分 SSD 提供
    #[serde(default)]
    pub read_bytes: Option<u64>,
    /// 剩余寿命(%),只有 SSD 提供
    #[serde(default)]
    pub life_left_percent: Option<u8>,
    /// 没正常关机就断电的次数
    #[serde(default)]
    pub unsafe_shutdowns: Option<u64>,
    /// 数据校验出错次数,正常是 0
    #[serde(default)]
    pub media_errors: Option<u64>,
    /// 硬盘自己报的严重警告,0 是没有(NVMe 才有)
    #[serde(default)]
    pub critical_warning: Option<u8>,
    /// 已重映射扇区数(SMART 05,机械盘重点看)
    #[serde(default)]
    pub reallocated_sectors: Option<u64>,
    /// 待映射扇区数(SMART C5)
    #[serde(default)]
    pub pending_sectors: Option<u64>,
    /// 无法校正扇区数(SMART C6)
    #[serde(default)]
    pub uncorrectable_sectors: Option<u64>,
    /// 当前温度(°C)
    #[serde(default)]
    pub temperature_celsius: Option<u8>,
    /// Windows Storage Reliability Counter reported maximum normal operating temperature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature_max_celsius: Option<u8>,
    /// Uncorrected read errors reported by the Windows storage reliability provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_errors_uncorrected: Option<u64>,
    /// Uncorrected write errors reported by the Windows storage reliability provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_errors_uncorrected: Option<u64>,
    /// Device wear indicator (0–100%; 100 means the estimated wear limit was reached).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wear_percent: Option<u8>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Display {
    pub name: Option<String>,
    /// EDID 里的三字母厂商代码,如 `GSM`
    pub manufacturer: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub refresh_hz: Option<u32>,
    /// 对角线尺寸(英寸),从 EDID 算
    pub diagonal_inch: Option<f32>,
    pub primary: bool,
    /// 生产日期(EDID),如 `2023 年第 12 周`
    #[serde(default)]
    pub manufactured: Option<String>,
    /// EDID 序列号(文本描述符优先,退回二进制序列号)
    #[serde(default)]
    pub serial: Option<String>,
    /// 序列号来源：EDID 文本、WMI 或 EDID 数字编号；旧客户端可能不提供。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_source: Option<String>,
    /// 产品代码,如 `B7F1`
    #[serde(default)]
    pub product_code: Option<String>,
    /// 完整 PnP 标识(厂商代码 + 产品代码),如 `GSMB7F1`
    #[serde(default)]
    pub pnp_id: Option<String>,
    /// EDID 版本,如 `1.4`
    #[serde(default)]
    pub edid_version: Option<String>,
    /// 面板物理尺寸(毫米)
    #[serde(default)]
    pub width_mm: Option<u32>,
    #[serde(default)]
    pub height_mm: Option<u32>,
    /// 首选(原生)分辨率,来自第一个详细时序
    #[serde(default)]
    pub native_width: Option<u32>,
    #[serde(default)]
    pub native_height: Option<u32>,
    /// 输入接口与色深,如 `DisplayPort · 8 bit`
    #[serde(default)]
    pub input_type: Option<String>,
    /// 伽马值,如 `2.2`
    #[serde(default)]
    pub gamma: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Os {
    /// 如 `Windows 11 Pro`
    pub name: Option<String>,
    /// 如 `24H2`
    pub display_version: Option<String>,
    /// 如 `26100.2314`
    pub build: Option<String>,
    /// `YYYY-MM-DD`
    pub install_date: Option<String>,
    /// `64 位` / `ARM64` 等
    pub arch: Option<String>,
    #[serde(default)]
    pub hostname: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct InstalledProgram {
    pub name: Option<String>,
    pub version: Option<String>,
    pub publisher: Option<String>,
    /// `YYYY-MM-DD`
    pub installed_on: Option<String>,
    /// 程序来源：缺省/`registry` 为注册表 Uninstall 项，`appx` 为应用商店包（AppX/MSIX）。
    /// AppX 作为独立来源展示，不参与软件基线匹配，避免系统包噪音与口径混淆。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct WindowsHotfix {
    pub id: Option<String>,
    pub description: Option<String>,
    /// `YYYY-MM-DD`
    pub installed_on: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Battery {
    pub name: Option<String>,
    pub design_mwh: Option<u32>,
    pub full_mwh: Option<u32>,
    /// 损耗百分比,0~100
    pub wear_percent: Option<f32>,
    /// 当前状态:`charging` / `discharging` / `idle`;读不到为 None
    #[serde(default)]
    pub state: Option<String>,
    /// 当前充电功率(W);未在充电或读不到为 None
    #[serde(default)]
    pub charge_power_w: Option<f64>,
    /// 当前放电功率(W);未在放电或读不到为 None
    #[serde(default)]
    pub discharge_power_w: Option<f64>,
}
