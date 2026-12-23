//! 纯文本配置单:命令行输出和界面上"一键复制全部配置"共用这一份,保证两边一致。

use crate::HardwareInfo;
use crate::WifiInfo;
use crate::parse::{format_binary, format_decimal, format_vram};
use std::fmt::Write;

const UNKNOWN: &str = "未知";

fn or_unknown(v: Option<String>) -> String {
    v.unwrap_or_else(|| UNKNOWN.to_string())
}

fn line(out: &mut String, label: &str, value: Option<String>) {
    let _ = writeln!(out, "  {label}:{}", or_unknown(value));
}

/// 生成纯文本配置单。
pub fn to_text(info: &HardwareInfo) -> String {
    let mut o = String::new();

    if let Some(c) = &info.computer {
        let name = [c.manufacturer.clone(), c.model.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        let _ = writeln!(o, "【整机】{name}");
    }

    o.push_str("【处理器】\n");
    match &info.cpu {
        Some(c) => {
            line(&mut o, "型号", c.name.clone());
            line(&mut o, "厂商", c.vendor.clone());
            line(
                &mut o,
                "核心 / 线程",
                match (c.cores, c.threads) {
                    (Some(a), Some(b)) => Some(format!("{a} 核 / {b} 线程")),
                    (None, Some(b)) => Some(format!("未知 / {b} 线程")),
                    (Some(a), None) => Some(format!("{a} 核 / 未知")),
                    (None, None) => None,
                },
            );
            line(&mut o, "基础频率", c.base_mhz.map(mhz));
            line(&mut o, "最大频率", c.max_mhz.map(mhz));
            line(
                &mut o,
                "缓存",
                (!c.caches.is_empty()).then(|| {
                    c.caches
                        .iter()
                        .map(|k| format!("L{} {} {} × {}", k.level, k.kind, k.count, kb(k.size_kb)))
                        .collect::<Vec<_>>()
                        .join(",")
                }),
            );
            line(
                &mut o,
                "指令集",
                (!c.features.is_empty()).then(|| c.features.join(" ")),
            );
            line(&mut o, "插槽", c.socket.clone());
        }
        None => line(&mut o, "型号", None),
    }

    o.push_str("【主板】\n");
    match &info.motherboard {
        Some(b) => {
            line(&mut o, "厂商", b.manufacturer.clone());
            line(&mut o, "型号", b.product.clone());
            line(
                &mut o,
                "BIOS",
                match (&b.bios_vendor, &b.bios_version) {
                    (Some(v), Some(ver)) => Some(format!("{v} {ver}")),
                    (v, ver) => v.clone().or(ver.clone()),
                },
            );
            line(&mut o, "BIOS 日期", b.bios_date.clone());
        }
        None => line(&mut o, "型号", None),
    }

    o.push_str("【内存】\n");
    match &info.memory {
        Some(m) => {
            line(&mut o, "总容量", m.total_bytes.map(format_binary));
            line(
                &mut o,
                "通道",
                m.channels.clone().map(|c| format!("{c}(推测)")),
            );
            for (i, md) in m.modules.iter().enumerate() {
                let mut parts = vec![
                    or_unknown(md.capacity_bytes.map(format_binary)),
                    or_unknown(md.kind.clone()),
                ];
                if let Some(c) = md.configured_mts {
                    parts.push(format!("运行 {c} MT/s"));
                }
                if let Some(r) = md.rated_mts {
                    parts.push(format!("标称 {r} MT/s"));
                }
                parts.push(or_unknown(md.manufacturer.clone()));
                if let Some(p) = &md.part_number {
                    parts.push(p.clone());
                }
                let slot = md
                    .slot
                    .clone()
                    .unwrap_or_else(|| format!("第 {} 条", i + 1));
                let _ = writeln!(o, "  {slot}:{}", parts.join(" · "));
            }
        }
        None => line(&mut o, "总容量", None),
    }

    o.push_str("【显卡】\n");
    if info.gpus.is_empty() {
        line(&mut o, "型号", None);
    }
    for g in &info.gpus {
        let _ = writeln!(
            o,
            "  {}:显存 {} · 驱动 {} · 驱动日期 {}",
            or_unknown(g.name.clone()),
            or_unknown(g.vram_bytes.map(format_vram)),
            or_unknown(g.driver_version.clone()),
            or_unknown(g.driver_date.clone()),
        );
    }

    o.push_str("【硬盘】\n");
    if info.disks.is_empty() {
        line(&mut o, "型号", None);
    }
    for d in &info.disks {
        let letters = if d.letters.is_empty() {
            String::new()
        } else {
            format!("({})", d.letters.join(" "))
        };
        let _ = writeln!(
            o,
            "  {}{letters}:{} · {} · {} · {}",
            or_unknown(d.model.clone()),
            or_unknown(d.size_bytes.map(format_decimal)),
            or_unknown(d.media.clone()),
            or_unknown(d.bus.clone()),
            or_unknown(d.health.clone()),
        );
    }

    o.push_str("【显示器】\n");
    if info.displays.is_empty() {
        line(&mut o, "型号", None);
    }
    for d in &info.displays {
        let res = match (d.width, d.height) {
            (Some(w), Some(h)) => Some(format!("{w}×{h}")),
            _ => None,
        };
        let _ = writeln!(
            o,
            "  {}{}:{} · {} · {}",
            or_unknown(d.name.clone()),
            if d.primary { "(主)" } else { "" },
            or_unknown(res),
            or_unknown(d.refresh_hz.map(|r| format!("{r} Hz"))),
            or_unknown(d.diagonal_inch.map(|i| format!("{i:.1} 英寸"))),
        );
        // 第二行:身份与面板参数(EDID)
        let mut details: Vec<String> = Vec::new();
        if let Some(code) = &d.manufacturer {
            details.push(format!("厂商 {code}"));
        }
        if let Some(serial) = &d.serial {
            details.push(format!("序列号 {serial}"));
        }
        if let Some(made) = &d.manufactured {
            details.push(format!("生产 {made}"));
        }
        if let (Some(w), Some(h)) = (d.native_width, d.native_height) {
            details.push(format!("原生 {w}×{h}"));
        }
        if let (Some(w), Some(h)) = (d.width_mm, d.height_mm) {
            details.push(format!("面板 {w}×{h} mm"));
        }
        if let Some(input) = &d.input_type {
            details.push(input.clone());
        }
        if let Some(version) = &d.edid_version {
            details.push(format!("EDID {version}"));
        }
        if let Some(gamma) = d.gamma {
            details.push(format!("γ {gamma:.1}"));
        }
        if !details.is_empty() {
            let _ = writeln!(o, "    {}", details.join(" · "));
        }
    }

    o.push_str("【网卡】\n");
    if info.network.is_empty() {
        line(&mut o, "型号", None);
    }
    for n in &info.network {
        let state = match (n.connected, n.speed_mbps) {
            (true, Some(s)) if s >= 1000 && s.is_multiple_of(1000) => {
                format!("已连接 {} Gbps", s / 1000)
            }
            (true, Some(s)) if s >= 1000 => format!("已连接 {:.1} Gbps", s as f64 / 1000.0),
            (true, Some(s)) => format!("已连接 {s} Mbps"),
            (true, None) => "已连接".to_string(),
            (false, _) => "未连接".to_string(),
        };
        let addresses = if n.ip_addresses.is_empty() {
            UNKNOWN.to_string()
        } else {
            n.ip_addresses.join(", ")
        };
        let _ = writeln!(
            o,
            "  {}:{state} · IP {addresses} · MAC {}",
            or_unknown(n.name.clone()),
            or_unknown(n.mac_address.clone()),
        );
        if let Some(wifi) = &n.wifi {
            let _ = writeln!(
                o,
                "    Wi-Fi:{} · {} · 信号 {} · 接收 {} · 发送 {}",
                or_unknown(wifi.ssid.clone()),
                wifi_channel_text(wifi),
                or_unknown(wifi.signal_percent.map(|v| format!("{v}%"))),
                or_unknown(wifi.rx_mbps.map(mbps)),
                or_unknown(wifi.tx_mbps.map(mbps)),
            );
        }
    }

    o.push_str("【声卡】\n");
    if info.audio.is_empty() {
        line(&mut o, "型号", None);
    }
    for a in &info.audio {
        let _ = writeln!(o, "  {}", or_unknown(a.name.clone()));
    }

    o.push_str("【系统】\n");
    match &info.os {
        Some(s) => {
            line(&mut o, "版本", s.name.clone());
            line(&mut o, "功能更新", s.display_version.clone());
            line(&mut o, "内部版本", s.build.clone());
            line(&mut o, "位数", s.arch.clone());
            line(&mut o, "主机名", s.hostname.clone());
            line(&mut o, "安装日期", s.install_date.clone());
        }
        None => line(&mut o, "版本", None),
    }

    o.push_str("【已安装程序】\n");
    if info.installed_programs.is_empty() {
        line(&mut o, "名称", None);
    }
    for p in &info.installed_programs {
        let _ = writeln!(
            o,
            "  {}{}:版本 {} · 厂商 {} · 安装日期 {}",
            if p.source.as_deref() == Some("appx") {
                "[商店应用] "
            } else {
                ""
            },
            or_unknown(p.name.clone()),
            or_unknown(p.version.clone()),
            or_unknown(p.publisher.clone()),
            or_unknown(p.installed_on.clone()),
        );
    }

    o.push_str("【系统更新】\n");
    if info.hotfixes.is_empty() {
        line(&mut o, "补丁", None);
    }
    for patch in &info.hotfixes {
        let _ = writeln!(
            o,
            "  {}:{} · 安装日期 {}",
            or_unknown(patch.id.clone()),
            or_unknown(patch.description.clone()),
            or_unknown(patch.installed_on.clone()),
        );
    }

    o.push_str("【电池】\n");
    match &info.battery {
        Some(b) => {
            line(&mut o, "名称", b.name.clone());
            line(&mut o, "设计容量", b.design_mwh.map(|v| format!("{v} mWh")));
            line(&mut o, "满充容量", b.full_mwh.map(|v| format!("{v} mWh")));
            line(&mut o, "损耗", b.wear_percent.map(|v| format!("{v:.1}%")));
            let state = match b.state.as_deref() {
                Some("charging") => Some("充电中".into()),
                Some("discharging") => Some("放电中".into()),
                Some("idle") => Some("未充放电".into()),
                _ => None,
            };
            line(&mut o, "状态", state);
            line(
                &mut o,
                "充电功率",
                b.charge_power_w.map(|v| format!("{v:.1} W")),
            );
            line(
                &mut o,
                "放电功率",
                b.discharge_power_w.map(|v| format!("{v:.1} W")),
            );
        }
        // 读取失败(错误里有"电池"这一节)时写未知,真没电池才写无电池
        None if info.errors.iter().any(|e| e.section == "电池") => {
            let _ = writeln!(o, "  {UNKNOWN}");
        }
        None => o.push_str("  无电池\n"),
    }

    if !info.errors.is_empty() {
        o.push_str("【读取失败】\n");
        for e in &info.errors {
            let _ = writeln!(o, "  {}:{}", e.section, e.message);
        }
    }
    let _ = writeln!(o, "\n由 炉大师 生成 · {}", info.collected_at);
    o
}

fn wifi_channel_text(wifi: &WifiInfo) -> String {
    let mut parts = Vec::new();
    if let Some(channel) = wifi.channel {
        parts.push(format!("信道 {channel}"));
    }
    if let Some(mhz) = wifi.frequency_mhz {
        parts.push(format!("{mhz} MHz"));
        if let Some(band) = wifi_band(mhz) {
            parts.push(band.into());
        }
    }
    if parts.is_empty() {
        UNKNOWN.into()
    } else {
        parts.join(" · ")
    }
}

fn wifi_band(mhz: u32) -> Option<&'static str> {
    match mhz {
        2400..=2500 => Some("2.4 GHz"),
        4900..=5900 => Some("5 GHz"),
        5925..=7125 => Some("6 GHz"),
        _ => None,
    }
}

fn mhz(v: u32) -> String {
    format!("{:.2} GHz", v as f64 / 1000.0)
}

fn kb(v: u32) -> String {
    if v >= 1024 && v.is_multiple_of(1024) {
        format!("{} MB", v / 1024)
    } else {
        format!("{v} KB")
    }
}

fn mbps(v: f64) -> String {
    if v >= 1000.0 {
        format!("{} Gbps", (v / 10.0).round() / 100.0)
    } else {
        format!("{} Mbps", (v * 10.0).round() / 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CollectError;

    /// 配置单里【电池】那一段的正文
    fn battery_section(info: &HardwareInfo) -> String {
        let text = to_text(info);
        let start = text.find("【电池】\n").unwrap() + "【电池】\n".len();
        let rest = &text[start..];
        let end = rest.find('【').or_else(|| rest.find("\n由")).unwrap();
        rest[..end].to_string()
    }

    #[test]
    fn wifi_信道频率和频段() {
        let wifi = WifiInfo {
            channel: Some(149),
            frequency_mhz: Some(5745),
            ..Default::default()
        };
        assert_eq!(wifi_channel_text(&wifi), "信道 149 · 5745 MHz · 5 GHz");
        assert_eq!(mbps(866.667), "866.7 Mbps");
        assert_eq!(mbps(2401.2), "2.4 Gbps");
    }

    #[test]
    fn 电池_没有电池() {
        let info = HardwareInfo::default();
        assert_eq!(battery_section(&info), "  无电池\n");
    }

    #[test]
    fn 电池_读取失败写未知() {
        let info = HardwareInfo {
            errors: vec![CollectError {
                section: "电池".into(),
                message: "读取超时".into(),
            }],
            ..Default::default()
        };
        assert_eq!(battery_section(&info), "  未知\n");
    }

    #[test]
    fn 电池_别的项失败不影响() {
        let info = HardwareInfo {
            errors: vec![CollectError {
                section: "显卡".into(),
                message: "读取超时".into(),
            }],
            ..Default::default()
        };
        assert_eq!(battery_section(&info), "  无电池\n");
    }
}
