//! 网卡通用采集:走 Windows 原生 IP Helper API,不依赖 WMI 类的属性集合。
//! WMI 在不同版本/语言系统上属性可能缺失,而 GetAdaptersAddresses 从 Vista 起稳定可用。

use super::SectionResult;
use crate::{NetAdapter, parse};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH,
    IP_ADAPTER_UNICAST_ADDRESS_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6};
use windows::core::PWSTR;

/// 初始缓冲区 16 KB,网卡多时按 API 返回的实际大小重试,最多重试 3 次。
const INITIAL_BUFFER: u32 = 16 * 1024;
const MAX_RETRIES: usize = 3;

pub fn collect() -> SectionResult<Vec<NetAdapter>> {
    let raw = collect_raw()?;
    let wifi_by_mac = with_timeout(
        super::devices::collect_wifi_by_mac,
        std::time::Duration::from_secs(2),
    )
    .and_then(Result::ok)
    .unwrap_or_default();
    Ok(raw
        .into_iter()
        .map(|item| NetAdapter {
            name: item.name,
            interface_index: item.interface_index,
            connected: item.connected,
            speed_mbps: item.speed_mbps,
            wifi: item
                .mac_address
                .as_deref()
                .and_then(|mac| wifi_by_mac.get(&mac.to_ascii_uppercase()).cloned()),
            mac_address: item.mac_address,
            ip_addresses: item.ip_addresses,
        })
        .collect())
}

pub fn collect_live() -> SectionResult<Vec<NetAdapter>> {
    Ok(collect_raw()?
        .into_iter()
        .map(|item| NetAdapter {
            name: item.name,
            interface_index: item.interface_index,
            connected: item.connected,
            speed_mbps: item.speed_mbps,
            mac_address: item.mac_address,
            ip_addresses: item.ip_addresses,
            wifi: None,
        })
        .collect())
}

fn collect_raw() -> SectionResult<Vec<RawAdapter>> {
    let mut buffer = vec![0u8; INITIAL_BUFFER as usize];
    let mut size = INITIAL_BUFFER;
    let mut raw = Vec::new();
    let mut succeeded = false;
    for _ in 0..MAX_RETRIES {
        let status = unsafe {
            GetAdaptersAddresses(
                0, // AF_UNSPEC:IPv4 + IPv6
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER,
                None,
                Some(buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                &mut size,
            )
        };
        match WIN32_ERROR(status) {
            ERROR_SUCCESS => {
                raw = read_adapters(buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>());
                succeeded = true;
                break;
            }
            ERROR_BUFFER_OVERFLOW => {
                buffer.resize(size as usize, 0);
            }
            error => return Err(format!("枚举网络适配器失败:0x{:08X}", error.0)),
        }
    }
    if !succeeded {
        return Err("枚举网络适配器失败:缓冲区不足".into());
    }
    // 一块网卡都没有说明系统接口没给出真实数据,报错比静默空列表更好排查。
    if raw.is_empty() {
        return Err("系统接口没有返回任何物理网卡".into());
    }
    Ok(raw)
}

/// 在独立线程里跑一段可能卡住的可选采集,超时就当没有。线程不杀,自己跑完即退出。
fn with_timeout<T, F>(task: F, budget: std::time::Duration) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if RUNNING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
        RUNNING.store(false, std::sync::atomic::Ordering::Release);
        if let Ok(value) = result {
            let _ = tx.send(value);
        }
    });
    rx.recv_timeout(budget).ok()
}

struct RawAdapter {
    name: Option<String>,
    interface_index: Option<u32>,
    connected: bool,
    speed_mbps: Option<u64>,
    mac_address: Option<String>,
    ip_addresses: Vec<String>,
}

fn read_adapters(mut current: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<RawAdapter> {
    let mut result = Vec::new();
    // API 保证链表 terminated;仍设上限,防止异常结构导致死循环。
    for _ in 0..256 {
        if current.is_null() {
            break;
        }
        let adapter = unsafe { &*current };
        // 跳过回环与隧道接口:它们不是可上报的物理网卡。
        if adapter.IfType != IF_TYPE_SOFTWARE_LOOPBACK && adapter.IfType != IF_TYPE_TUNNEL {
            let mac = read_mac(adapter);
            let name = parse::clean_opt(wide_opt(adapter.FriendlyName)).unwrap_or_default();
            // 蓝牙个人局域网 / Hotspot 虚拟网卡没有独立硬件价值,与旧版口径一致排除。
            let is_virtual = name.contains("蓝牙网络")
                || name.to_ascii_lowercase().contains("bluetooth")
                || name.starts_with("本地连接*");
            if mac.is_some() && !is_virtual {
                result.push(RawAdapter {
                    name: parse::clean_opt(Some(name)),
                    interface_index: (unsafe { adapter.Anonymous1.Anonymous.IfIndex } != 0)
                        .then_some(unsafe { adapter.Anonymous1.Anonymous.IfIndex }),
                    connected: adapter.OperStatus == IfOperStatusUp,
                    speed_mbps: parse::link_speed_mbps(adapter.ReceiveLinkSpeed),
                    mac_address: mac,
                    ip_addresses: read_ips(adapter.FirstUnicastAddress),
                });
            }
        }
        current = adapter.Next;
    }
    result
}

fn read_mac(adapter: &IP_ADAPTER_ADDRESSES_LH) -> Option<String> {
    let len = adapter.PhysicalAddressLength as usize;
    if !(6..=8).contains(&len) || len > adapter.PhysicalAddress.len() {
        return None;
    }
    let bytes = &adapter.PhysicalAddress[..len];
    // 全 0 或全 FF 是无效/占位 MAC。
    if bytes.iter().all(|b| *b == 0) || bytes.iter().all(|b| *b == 0xFF) {
        return None;
    }
    Some(
        bytes
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

fn read_ips(mut current: *const IP_ADAPTER_UNICAST_ADDRESS_LH) -> Vec<String> {
    let mut result = Vec::new();
    for _ in 0..128 {
        if current.is_null() {
            break;
        }
        let entry = unsafe { &*current };
        if let Some(text) = socket_address_text(&entry.Address) {
            let text = text.trim().to_string();
            // 链路本地地址每个网卡都有,对区分设备没有价值。
            // 169.254 自动私有地址每台机器都有,不用于区分设备;fe80 链路本地保留以兼容旧口径。
            if !text.is_empty() && !text.starts_with("169.254.") {
                result.push(text);
            }
        }
        current = entry.Next;
    }
    // IPv4 优先展示,与原来的口径一致。
    result.sort_by_key(|ip| !ip.contains('.'));
    result
}

fn socket_address_text(
    address: &windows::Win32::Networking::WinSock::SOCKET_ADDRESS,
) -> Option<String> {
    let pointer = address.lpSockaddr;
    if pointer.is_null() {
        return None;
    }
    // 只解析 IPv4/IPv6;其他地址族(如 IPX)直接跳过。
    let family = unsafe { *pointer.cast::<u16>() };
    if family == AF_INET.0 {
        let ipv4 = unsafe { &*pointer.cast::<SOCKADDR_IN>() };
        // 用 S_addr 的字节序逐段取,避免依赖联合体字段顺序。
        let raw = unsafe { ipv4.sin_addr.S_un.S_addr }.to_ne_bytes();
        return Some(format!("{}.{}.{}.{}", raw[0], raw[1], raw[2], raw[3]));
    }
    if family == AF_INET6.0 {
        let ipv6 = unsafe { &*pointer.cast::<SOCKADDR_IN6>() };
        let bytes = unsafe { ipv6.sin6_addr.u.Byte };
        return Some(format_ipv6(&bytes));
    }
    None
}

fn format_ipv6(bytes: &[u8; 16]) -> String {
    let words: Vec<u16> = (0..8)
        .map(|i| u16::from_be_bytes([bytes[i * 2], bytes[i * 2 + 1]]))
        .collect();
    // 找到最长的一段全 0(长度 >= 2)压缩成 ::,IPv6 标准写法。
    let mut best = (0usize, 0usize);
    let mut index = 0;
    while index < 8 {
        if words[index] == 0 {
            let start = index;
            while index < 8 && words[index] == 0 {
                index += 1;
            }
            if index - start > best.1 {
                best = (start, index - start);
            }
        } else {
            index += 1;
        }
    }
    if best.1 < 2 {
        return words
            .iter()
            .map(|w| format!("{w:x}"))
            .collect::<Vec<_>>()
            .join(":");
    }
    let (skip_at, skip_len) = best;
    let left = words[..skip_at]
        .iter()
        .map(|w| format!("{w:x}"))
        .collect::<Vec<_>>()
        .join(":");
    let right = words[skip_at + skip_len..]
        .iter()
        .map(|w| format!("{w:x}"))
        .collect::<Vec<_>>()
        .join(":");
    format!("{left}::{right}")
}

fn wide_opt(value: PWSTR) -> Option<String> {
    if value.is_null() {
        return None;
    }
    let text = unsafe { value.to_string() }.ok()?;
    parse::clean_opt(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_格式与占位符() {
        let mut adapter = IP_ADAPTER_ADDRESSES_LH {
            PhysicalAddressLength: 6,
            ..Default::default()
        };
        adapter.PhysicalAddress[..6].copy_from_slice(&[0x10, 0x6F, 0xD9, 0x75, 0xD3, 0x03]);
        assert_eq!(read_mac(&adapter).as_deref(), Some("10:6F:D9:75:D3:03"));

        adapter.PhysicalAddress[..6].fill(0);
        assert_eq!(read_mac(&adapter), None);
        adapter.PhysicalAddress[..6].fill(0xFF);
        assert_eq!(read_mac(&adapter), None);
    }

    #[test]
    fn 速率转_mbps() {
        assert_eq!(parse::link_speed_mbps(1_000_000_000), Some(1000));
        assert_eq!(parse::link_speed_mbps(u64::MAX), None);
    }
}
