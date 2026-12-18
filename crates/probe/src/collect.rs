use furnace_protocol::{
    CpuTelemetry, DiskTelemetry, MemoryTelemetry, NetworkTelemetry, SCHEMA_VERSION,
    TELEMETRY_SCHEMA_VERSION, TelemetryPayload, UploadPayload, WifiTelemetry,
};
#[cfg(not(windows))]
use hwinfo::{Cpu, HardwareInfo, Memory, Os, SerialInfo};
use sysinfo::{Disks, Networks, System};

#[cfg(windows)]
struct SensorWorker<T> {
    receiver: Option<std::sync::mpsc::Receiver<T>>,
    collect: fn() -> T,
}
#[cfg(windows)]
impl<T: Send + 'static> SensorWorker<T> {
    fn new(collect: fn() -> T) -> Self {
        let mut worker = Self {
            receiver: None,
            collect,
        };
        worker.start();
        worker
    }
    fn start(&mut self) {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let collect = self.collect;
        std::thread::spawn(move || {
            let _ = tx.send(collect());
        });
        self.receiver = Some(rx);
    }
    fn poll(&mut self) -> Option<T> {
        match self.receiver.as_ref()?.try_recv() {
            Ok(value) => {
                self.start();
                Some(value)
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.start();
                None
            }
        }
    }
}

pub struct Sampler {
    system: System,
    networks: Networks,
    network_sample_at: std::time::Instant,
    #[cfg(windows)]
    gpu: SensorWorker<Vec<(String, f32)>>,
    #[cfg(windows)]
    temperatures: SensorWorker<hwinfo::sampling::TemperatureSample>,
    #[cfg(windows)]
    battery: SensorWorker<Option<hwinfo::live::BatteryReading>>,
    #[cfg(windows)]
    wifi: SensorWorker<Option<hwinfo::WifiInfo>>,
    #[cfg(windows)]
    adapters: SensorWorker<Vec<hwinfo::NetAdapter>>,
    #[cfg(windows)]
    disk_io: SensorWorker<Option<(u64, u64)>>,
}

impl Sampler {
    pub fn new() -> Self {
        let mut system = System::new();
        system.refresh_cpu_all();
        system.refresh_memory();
        Self {
            system,
            networks: Networks::new_with_refreshed_list(),
            network_sample_at: std::time::Instant::now(),
            #[cfg(windows)]
            gpu: SensorWorker::new(hwinfo::live::gpu_usage),
            #[cfg(windows)]
            temperatures: SensorWorker::new(hwinfo::sampling::temperatures),
            #[cfg(windows)]
            battery: SensorWorker::new(hwinfo::live::battery),
            #[cfg(windows)]
            wifi: SensorWorker::new(hwinfo::live::wifi),
            #[cfg(windows)]
            adapters: SensorWorker::new(hwinfo::live::network_adapters),
            #[cfg(windows)]
            disk_io: SensorWorker::new(hwinfo::live::disk_io),
        }
    }

    pub fn collect(&mut self, id: &str) -> Option<TelemetryPayload> {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.networks.refresh(true);
        let sampled_at = std::time::Instant::now();
        let elapsed = sampled_at.duration_since(self.network_sample_at);
        self.network_sample_at = sampled_at;
        let total = self.system.total_memory();
        let cpus = self.system.cpus();
        if total == 0 || cpus.is_empty() {
            return None;
        }
        let available = self.system.available_memory().min(total);
        let used = total - available;
        let usage = cpus.iter().map(|cpu| cpu.cpu_usage()).sum::<f32>() / cpus.len() as f32;
        if !usage.is_finite() {
            return None;
        }
        let disks = Disks::new_with_refreshed_list()
            .list()
            .iter()
            .filter_map(|disk| {
                let total = disk.total_space();
                if total == 0 {
                    return None;
                }
                let free = disk.available_space().min(total);
                Some(DiskTelemetry {
                    mount: disk.mount_point().to_string_lossy().into_owned(),
                    total_bytes: total,
                    free_bytes: free,
                    usage_percent: ((total - free) as f64 * 100.0 / total as f64) as f32,
                })
            })
            .collect();
        let mut ip_addresses = Vec::new();
        let mut mac_addresses = Vec::new();
        let mut network = Vec::new();
        #[cfg(windows)]
        let adapters = self.adapters.poll().unwrap_or_default();
        for (name, interface) in &self.networks {
            for network in interface.ip_networks() {
                if !network.addr.is_loopback() && !network.addr.is_unspecified() {
                    let address = network.addr.to_string();
                    if !ip_addresses.contains(&address) {
                        ip_addresses.push(address);
                    }
                }
            }
            if interface.ip_networks().iter().any(|ip| {
                !ip.addr.is_loopback() && !ip.addr.is_unspecified() && !ip.addr.is_multicast()
            }) {
                #[cfg(windows)]
                let adapter = {
                    let mac = interface.mac_address().to_string();
                    let mut matches = adapters.iter().filter(|item| {
                        item.mac_address
                            .as_deref()
                            .is_some_and(|value| value.eq_ignore_ascii_case(&mac))
                    });
                    let first = matches.next();
                    let local_count = self
                        .networks
                        .iter()
                        .filter(|(_, other)| {
                            other.mac_address().to_string().eq_ignore_ascii_case(&mac)
                        })
                        .count();
                    if local_count == 1 && matches.next().is_none() {
                        first
                    } else {
                        None
                    }
                };
                #[cfg(windows)]
                let (interface_index_value, link_speed_bps_value) = (
                    adapter.and_then(|item| item.interface_index),
                    adapter
                        .filter(|item| item.connected)
                        .and_then(|item| item.speed_mbps)
                        .filter(|value| *value > 0)
                        .and_then(|value| value.checked_mul(1_000_000)),
                );
                #[cfg(not(windows))]
                let (interface_index_value, link_speed_bps_value) = (None, None);
                network.push(NetworkTelemetry {
                    name: name.to_owned(),
                    mac_address: {
                        let mac = interface.mac_address().to_string().to_uppercase();
                        (mac != "00:00:00:00:00:00").then_some(mac)
                    },
                    ip_addresses: interface
                        .ip_networks()
                        .iter()
                        .filter(|ip| {
                            !ip.addr.is_loopback()
                                && !ip.addr.is_unspecified()
                                && !ip.addr.is_multicast()
                        })
                        .map(|ip| ip.addr.to_string())
                        .collect(),
                    interface_index: interface_index_value.unwrap_or(0),
                    interface_index_value,
                    received_bytes_total: interface.total_received(),
                    sent_bytes_total: interface.total_transmitted(),
                    receive_bytes_per_second: bytes_per_second(interface.received(), elapsed),
                    send_bytes_per_second: bytes_per_second(interface.transmitted(), elapsed),
                    link_speed_bps: link_speed_bps_value.unwrap_or(0),
                    link_speed_bps_value,
                });
            }
            let mac = interface.mac_address().to_string().to_uppercase();
            if mac != "00:00:00:00:00:00" && !mac_addresses.contains(&mac) {
                mac_addresses.push(mac);
            }
        }
        #[cfg(windows)]
        let (gpus, temperatures, battery, wifi) = {
            let gpus = self
                .gpu
                .poll()
                .unwrap_or_default()
                .into_iter()
                .map(|(name, usage)| furnace_protocol::GpuTelemetry {
                    name,
                    usage_percent: Some(usage),
                    temperature_celsius: None,
                })
                .collect();
            let temperatures = self.temperatures.poll().unwrap_or_default();
            let temperatures = furnace_protocol::TemperatureTelemetry {
                cpu_celsius: temperatures.cpu_celsius,
                gpu_celsius: temperatures.gpu_celsius,
                disk_celsius: temperatures.disk_celsius,
            };
            let battery =
                self.battery
                    .poll()
                    .flatten()
                    .map(|b| furnace_protocol::BatteryTelemetry {
                        state: Some(b.state),
                        charge_percent: b.charge_percent,
                        charge_power_w: b.charge_power_w,
                        discharge_power_w: b.discharge_power_w,
                    });
            let wifi = self.wifi.poll().flatten().map(|item| WifiTelemetry {
                ssid: item.ssid,
                signal_percent: item.signal_percent,
                channel: item.channel,
                frequency_mhz: item.frequency_mhz,
                receive_mbps: item.rx_mbps,
                transmit_mbps: item.tx_mbps,
            });
            (gpus, temperatures, battery, wifi)
        };
        Some(TelemetryPayload {
            #[cfg(windows)]
            gpus,
            #[cfg(windows)]
            temperatures,
            #[cfg(windows)]
            battery,
            #[cfg(windows)]
            wifi,
            #[cfg(not(windows))]
            gpus: Vec::new(),
            #[cfg(not(windows))]
            temperatures: Default::default(),
            #[cfg(not(windows))]
            battery: None,
            #[cfg(not(windows))]
            wifi: None,
            schema_version: TELEMETRY_SCHEMA_VERSION,
            connectivity: Vec::new(),
            recent_errors: Vec::new(),
            backfill: Vec::new(),
            client_id: id.into(),
            agent_version: env!("CARGO_PKG_VERSION").into(),
            collected_at: chrono::Utc::now().to_rfc3339(),
            uptime_seconds: System::uptime(),
            cpu: CpuTelemetry {
                usage_percent: usage.clamp(0.0, 100.0),
                logical_cores: cpus.len() as u32,
            },
            memory: MemoryTelemetry {
                total_bytes: total,
                used_bytes: used,
                available_bytes: available,
                usage_percent: (used as f64 * 100.0 / total as f64) as f32,
            },
            disks,
            #[cfg(windows)]
            disk_io: self.disk_io.poll().flatten().map(
                |(read_bytes_per_second, write_bytes_per_second)| {
                    furnace_protocol::DiskIoTelemetry {
                        read_bytes_per_second,
                        write_bytes_per_second,
                    }
                },
            ),
            #[cfg(not(windows))]
            disk_io: None,
            network,
            ip_addresses,
            mac_addresses,
            sampling_interval_seconds: (1..=86_400)
                .contains(&elapsed.as_secs())
                .then_some(elapsed.as_secs() as u32),
        })
    }
}

fn bytes_per_second(bytes: u64, elapsed: std::time::Duration) -> u64 {
    if elapsed < std::time::Duration::from_secs(1) {
        return 0;
    }
    (bytes as f64 / elapsed.as_secs_f64()).min(u64::MAX as f64) as u64
}

pub fn inventory(id: &str) -> UploadPayload {
    #[cfg(windows)]
    let (hardware, serials) = (hwinfo::collect(), hwinfo::collect_serials());
    #[cfg(not(windows))]
    let (hardware, serials) = unix_inventory();
    UploadPayload {
        schema_version: SCHEMA_VERSION,
        client_id: id.into(),
        app_version: env!("CARGO_PKG_VERSION").into(),
        client_kind: furnace_protocol::ClientKind::Probe,
        hardware,
        serials,
    }
}

#[cfg(not(windows))]
fn unix_inventory() -> (HardwareInfo, SerialInfo) {
    let mut system = System::new();
    system.refresh_cpu_all();
    system.refresh_memory();
    let cpus = system.cpus();
    let cpu = cpus.first().map(|cpu| Cpu {
        name: hwinfo::parse::clean(cpu.brand()),
        vendor: hwinfo::parse::clean(cpu.vendor_id()),
        cores: System::physical_core_count().and_then(|n| u32::try_from(n).ok()),
        threads: u32::try_from(cpus.len()).ok(),
        ..Default::default()
    });
    let os = Os {
        name: System::long_os_version().or_else(System::name),
        build: System::kernel_version(),
        arch: Some(std::env::consts::ARCH.into()),
        hostname: System::host_name(),
        ..Default::default()
    };
    let mut info = HardwareInfo {
        cpu,
        os: Some(os),
        memory: Some(Memory {
            total_bytes: (system.total_memory() > 0).then_some(system.total_memory()),
            ..Default::default()
        }),
        collected_at: chrono::Local::now().format("%F %T").to_string(),
        ..Default::default()
    };
    info.errors.push(hwinfo::CollectError {
        section: "agnet 采集".into(),
        message: "此平台仅采集可读取的系统、CPU、内存和部分设备标识；未实现的字段保留未知".into(),
    });
    let mut serials = SerialInfo {
        collected_at: info.collected_at.clone(),
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    linux_inventory(&mut info, &mut serials);
    #[cfg(target_os = "macos")]
    mac_inventory(&mut info, &mut serials);
    (info, serials)
}

#[cfg(target_os = "linux")]
fn linux_inventory(info: &mut HardwareInfo, serials: &mut SerialInfo) {
    fn read(path: impl AsRef<std::path::Path>) -> Option<String> {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| hwinfo::parse::clean(&s))
    }
    let base = std::path::Path::new("/sys/class/dmi/id");
    let manufacturer = read(base.join("sys_vendor"));
    let model = read(base.join("product_name"));
    if manufacturer.is_some() || model.is_some() {
        info.computer = Some(hwinfo::Computer {
            manufacturer: manufacturer.clone(),
            model: model.clone(),
        });
    }
    let board_vendor = read(base.join("board_vendor"));
    let board_name = read(base.join("board_name"));
    if board_vendor.is_some() || board_name.is_some() {
        info.motherboard = Some(hwinfo::Motherboard {
            manufacturer: board_vendor.clone(),
            product: board_name.clone(),
            bios_vendor: read(base.join("bios_vendor")),
            bios_version: read(base.join("bios_version")),
            ..Default::default()
        });
    }
    let device = |name: Option<String>, path: &str| {
        let serial = read(base.join(path))
            .as_deref()
            .and_then(hwinfo::parse::clean_serial);
        (name.is_some() || serial.is_some()).then_some(hwinfo::DeviceSerial { name, serial })
    };
    serials.computer = device(model, "product_serial");
    serials.motherboard = device(board_name, "board_serial");
    // Linux DMI 并没有独立的 BIOS 序列号，不把整机或主板编号冒充 BIOS 编号。
    if let Ok(entries) = std::fs::read_dir("/sys/class/block") {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.join("partition").exists() || !path.join("device").exists() {
                continue;
            }
            let model = read(path.join("device/model"));
            let sectors = read(path.join("size")).and_then(|s| s.parse::<u64>().ok());
            let size_bytes = sectors.and_then(|n| n.checked_mul(512)).filter(|n| *n > 0);
            let bus = std::fs::canonicalize(&path)
                .ok()
                .and_then(|p| p.to_str().map(str::to_owned))
                .filter(|p| p.contains("/usb"));
            let serial = read(path.join("device/serial"))
                .as_deref()
                .and_then(hwinfo::parse::clean_serial);
            if model.is_none() && size_bytes.is_none() {
                continue;
            }
            info.disks.push(hwinfo::Disk {
                model: model.clone(),
                size_bytes,
                bus: bus.map(|_| "USB".into()),
                ..Default::default()
            });
            serials.disks.push(hwinfo::DeviceSerial {
                name: model,
                serial,
            });
        }
    }
}

#[cfg(target_os = "macos")]
fn mac_inventory(info: &mut HardwareInfo, serials: &mut SerialInfo) {
    let Ok(output) = std::process::Command::new("/usr/sbin/system_profiler")
        .args(["SPHardwareDataType", "-json"])
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return;
    };
    let Some(item) = value
        .get("SPHardwareDataType")
        .and_then(|v| v.as_array())
        .and_then(|items| items.first())
    else {
        return;
    };
    let string = |key| {
        item.get(key)
            .and_then(|v| v.as_str())
            .and_then(hwinfo::parse::clean)
    };
    let model = string("machine_model");
    info.computer = Some(hwinfo::Computer {
        manufacturer: Some("Apple".into()),
        model: model.clone(),
    });
    serials.computer = Some(hwinfo::DeviceSerial {
        name: model,
        serial: string("serial_number")
            .as_deref()
            .and_then(hwinfo::parse::clean_serial),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_rate_uses_actual_elapsed_time() {
        assert_eq!(
            bytes_per_second(1500, std::time::Duration::from_secs(30)),
            50
        );
        assert_eq!(
            bytes_per_second(1500, std::time::Duration::from_millis(500)),
            0
        );
    }

    #[test]
    fn sampler_reports_network_interfaces_when_system_has_usable_addresses() {
        let mut sampler = Sampler::new();
        let sample = sampler.collect("test-agent").expect("sample");
        let has_usable = sampler.networks.iter().any(|(_, iface)| {
            iface.ip_networks().iter().any(|ip| {
                !ip.addr.is_loopback() && !ip.addr.is_unspecified() && !ip.addr.is_multicast()
            })
        });
        if has_usable {
            assert!(!sample.network.is_empty());
        }
        for interface in &sample.network {
            assert!(!interface.name.is_empty());
            assert!(interface.received_bytes_total >= interface.receive_bytes_per_second);
        }
    }

    #[cfg(windows)]
    #[test]
    fn slow_sensor_worker_never_blocks_sampler() {
        fn slow() -> u8 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            7
        }
        let mut worker = SensorWorker::new(slow);
        let start = std::time::Instant::now();
        assert_eq!(worker.poll(), None);
        assert!(start.elapsed() < std::time::Duration::from_millis(150));
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert_eq!(worker.poll(), Some(7));
    }

    #[test]
    fn inventory_marks_the_client_as_a_probe() {
        let payload = inventory("test-probe-id");
        assert_eq!(payload.client_kind, furnace_protocol::ClientKind::Probe);
        assert_eq!(payload.client_id, "test-probe-id");
    }
}
