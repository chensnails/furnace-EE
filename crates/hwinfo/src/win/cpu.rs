//! 处理器:WMI `Win32_Processor` 给型号、核心数、标称频率、插槽;
//! CPUID 0x16 补 Intel 的基础频率和睿频上限(AMD 没有这套叶子);缓存走 `GetLogicalProcessorInformationEx`;
//! 指令集用标准库的运行时检测。WMI 的 MaxClockSpeed 无法可靠表示基础频率。

use super::{SectionResult, util};
use crate::{Cpu, parse};
use serde::Deserialize;
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationCache, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Win32Processor {
    name: Option<String>,
    manufacturer: Option<String>,
    number_of_cores: Option<u32>,
    number_of_logical_processors: Option<u32>,
    max_clock_speed: Option<u32>,
    socket_designation: Option<String>,
}

pub fn collect() -> SectionResult<Cpu> {
    let mut cpu = Cpu::default();

    // WMI 读不到不算整项失败,后面还有 CPUID 兜底
    let wmi_rows: Vec<Win32Processor> = util::wmi("ROOT\\CIMV2")
        .and_then(|con| {
            util::query(
                &con,
                "SELECT Name, Manufacturer, NumberOfCores, NumberOfLogicalProcessors, \
                 MaxClockSpeed, SocketDesignation FROM Win32_Processor",
            )
        })
        .unwrap_or_default();
    if let Some(first) = wmi_rows.first() {
        cpu.name = parse::clean_opt(first.name.clone());
        cpu.vendor = first.manufacturer.as_deref().and_then(parse::cpu_vendor);
        cpu.socket = parse::clean_opt(first.socket_designation.clone());
        // 多路服务器把每颗 CPU 的核心数加起来
        cpu.cores = sum(wmi_rows.iter().map(|r| r.number_of_cores));
        cpu.threads = sum(wmi_rows.iter().map(|r| r.number_of_logical_processors));
    }

    let id = cpuid::read();
    if cpu.name.is_none() {
        cpu.name = id.brand.as_deref().and_then(parse::clean);
    }
    if cpu.vendor.is_none() {
        cpu.vendor = id.vendor.as_deref().and_then(parse::cpu_vendor);
    }
    (cpu.base_mhz, cpu.max_mhz) = assign_frequencies(
        wmi_rows.first().and_then(|first| first.max_clock_speed),
        id.freq_mhz,
    );
    if cpu.base_mhz.is_none() {
        cpu.base_mhz = turbo::base_lookup(cpu.name.as_deref());
    }
    // Windows 不暴露睿频上限,CPUID 在新平台上又给 0,只能按型号查表补齐;
    // 表里查不到就留空,不拿基础频率冒充最大频率
    if cpu.max_mhz.is_none() {
        cpu.max_mhz = turbo::lookup(cpu.name.as_deref(), cpu.base_mhz);
    }
    if cpu.threads.is_none() {
        cpu.threads = std::thread::available_parallelism()
            .ok()
            .map(|n| n.get() as u32);
    }

    cpu.caches = caches().unwrap_or_default();
    cpu.features = features();

    if cpu.name.is_none() && cpu.threads.is_none() {
        return Err("WMI 和 CPUID 都读不到处理器信息".into());
    }
    Ok(cpu)
}

/// 固件频率的含义因机器而异，基础频率只使用 CPUID。
fn assign_frequencies(
    wmi_nominal: Option<u32>,
    cpuid: Option<(u32, u32)>,
) -> (Option<u32>, Option<u32>) {
    let plausible = |value: u32| (1..=10_000).contains(&value);
    let _ = wmi_nominal;
    let cpuid_base = cpuid.and_then(|(base, _)| plausible(base).then_some(base));
    let base = cpuid_base;
    let max = cpuid
        .and_then(|(_, max)| plausible(max).then_some(max))
        .filter(|&max| base.is_none_or(|base| max > base));
    (base, max)
}

/// 把读得到的加起来;一个都读不到为 None
fn sum(values: impl Iterator<Item = Option<u32>>) -> Option<u32> {
    values.flatten().reduce(|a, b| a + b)
}

fn caches() -> Option<Vec<crate::Cache>> {
    let mut len = 0u32;
    // 第一次只问需要多大的缓冲区,返回"缓冲区不够"是预期的
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationCache, None, &mut len) };
    if len == 0 {
        return None;
    }
    // 用 u64 数组保证 8 字节对齐,末尾多留一个结构体的余量,按结构体读最后一条也不越界
    let struct_size = size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    let mut buf = vec![0u64; (len as usize + struct_size) / 8 + 1];
    unsafe {
        GetLogicalProcessorInformationEx(RelationCache, Some(buf.as_mut_ptr().cast()), &mut len)
    }
    .ok()?;

    let base = buf.as_ptr().cast::<u8>();
    let mut raw: Vec<parse::RawCache> = Vec::new();
    let mut offset = 0usize;
    while offset < len as usize {
        let rec = unsafe {
            &*base
                .add(offset)
                .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()
        };
        if rec.Relationship == RelationCache {
            let c = unsafe { rec.Anonymous.Cache };
            raw.push((c.Level, c.Type.0, c.CacheSize));
        }
        if rec.Size == 0 {
            break;
        }
        offset += rec.Size as usize;
    }
    Some(parse::aggregate_caches(&raw))
}

fn features() -> Vec<String> {
    let mut out = Vec::new();
    #[cfg(target_arch = "x86_64")]
    {
        macro_rules! check {
            ($($feat:tt => $label:expr),* $(,)?) => {
                $( if std::arch::is_x86_feature_detected!($feat) { out.push($label.to_string()); } )*
            };
        }
        check!(
            "sse4.2" => "SSE4.2",
            "avx" => "AVX",
            "avx2" => "AVX2",
            "fma" => "FMA3",
            "avx512f" => "AVX-512F",
            "avx512vnni" => "AVX-512 VNNI",
            "avxvnni" => "AVX-VNNI",
            "aes" => "AES-NI",
            "sha" => "SHA",
            "bmi2" => "BMI2",
        );
    }
    out
}

/// CPUID 读取。只在 x86_64 上有,其它架构全部返回空。
mod cpuid {
    #[derive(Default)]
    pub struct Info {
        pub vendor: Option<String>,
        pub brand: Option<String>,
        /// (基础, 最大) MHz,只有 Intel 的 0x16 叶子给
        pub freq_mhz: Option<(u32, u32)>,
    }

    #[cfg(target_arch = "x86_64")]
    pub fn read() -> Info {
        #[allow(unused_unsafe)]
        fn id(leaf: u32) -> [u32; 4] {
            let r = unsafe { std::arch::x86_64::__cpuid(leaf) };
            [r.eax, r.ebx, r.ecx, r.edx]
        }
        let bytes =
            |regs: &[u32]| -> Vec<u8> { regs.iter().flat_map(|r| r.to_le_bytes()).collect() };

        let leaf0 = id(0);
        let max_leaf = leaf0[0];
        let vendor = String::from_utf8_lossy(&bytes(&[leaf0[1], leaf0[3], leaf0[2]])).into_owned();

        let max_ext = id(0x8000_0000)[0];
        let brand = (max_ext >= 0x8000_0004).then(|| {
            let mut b = Vec::new();
            for leaf in 0x8000_0002..=0x8000_0004u32 {
                b.extend(bytes(&id(leaf)));
            }
            String::from_utf8_lossy(&b).trim_matches('\0').to_string()
        });

        let freq_mhz = (vendor == "GenuineIntel" && max_leaf >= 0x16)
            .then(|| id(0x16))
            .and_then(|r| {
                let (base, max) = (r[0] & 0xFFFF, r[1] & 0xFFFF);
                // 新平台(Raptor Lake / Arrow Lake)常有 EBX 为 0 或等于基础频率的情况,
                // 只要 EAX 有效就先保留,最大频率交给 assign_frequencies 判断
                (base > 0 || max > 0).then_some((base, max))
            });

        Info {
            vendor: Some(vendor),
            brand,
            freq_mhz,
        }
    }

    #[cfg(not(target_arch = "x86_64"))]
    pub fn read() -> Info {
        Info::default()
    }
}

/// 型号 → 睿频上限(MHz)。Windows 没有稳定接口给睿频,CPUID 0x16 在新平台上返回 0,
/// 所以只能按型号查表;表里没有就留空,比显示错误的值好。
/// 只收常见办公/整机型号,新增前先确认官方规格页的"最大睿频频率"。
mod turbo {
    /// (型号关键字, 最大睿频 MHz)。关键字按大写、去噪后匹配,且要求后面不再跟字母数字,
    /// 这样 `I5-13500` 不会误配到 `I5-13500H`。
    const TABLE: &[(&str, u32)] = &[
        // Intel 官方规格（服务器快照中出现的型号）
        ("ULTRA 5 336H", 4600),
        ("I5-14500", 5000),
        ("I7-1165G7", 4700),
        // Intel Core Ultra 200S / 200H(Arrow Lake)
        ("ULTRA 5 225H", 4900),
        ("ULTRA 5 225", 4900),
        ("ULTRA 7 265K", 5500),
        ("ULTRA 7 265", 5300),
        // Intel Core Ultra 100H(Meteor Lake)
        ("ULTRA 5 125H", 4500),
        ("ULTRA 7 155H", 4800),
        // 13 代桌面
        ("I3-13100", 4500),
        ("I5-13400", 4600),
        ("I5-13500", 4800),
        ("I5-13600K", 5100),
        ("I7-13700", 5200),
        ("I9-13900", 5600),
        // 13 代移动
        ("I5-13500H", 4700),
        ("I7-13620H", 4900),
        ("I7-13700H", 5000),
        ("I9-13900H", 5400),
        // 12 代
        ("I3-12100", 4300),
        ("I5-12400", 4400),
        ("I5-12500", 4600),
        ("I5-12600K", 4900),
        ("I7-12700", 4900),
        ("I9-12900", 5100),
        ("I5-1235U", 4400),
        ("I7-1255U", 4700),
        // 11 代
        ("I5-11400", 4400),
        ("I7-11700", 4900),
        // 10 代
        ("I5-10400", 4300),
        ("I7-10700", 4800),
        // 8 代低压
        ("I5-8250U", 3400),
        ("I5-8259U", 3800),
        ("I5-8265U", 3900),
        ("I7-8550U", 4000),
        // AMD 锐龙 5000 移动
        ("RYZEN 5 5600H", 4200),
        ("RYZEN 7 5800H", 4400),
        ("RYZEN 5 5600U", 4200),
        ("RYZEN 7 5800U", 4400),
        // AMD 锐龙 5000 桌面
        ("RYZEN 5 5600G", 4400),
        ("RYZEN 5 5600", 4400),
        ("RYZEN 7 5700G", 4600),
        // AMD 锐龙 3000 / 7000
        ("RYZEN 5 3600", 4200),
        ("RYZEN 7 3700X", 4400),
        ("RYZEN 5 7600", 5100),
        ("RYZEN 7 7700", 5300),
        ("RYZEN 9 7900", 5400),
    ];

    /// 仅补充已核实的固定型号规格；未知型号保持空值。
    pub fn base_lookup(name: Option<&str>) -> Option<u32> {
        let name = normalize(name?);
        [
            ("RYZEN 5 5600H", 3300),
            ("ULTRA 5 225", 3300),
            ("ULTRA 5 336H", 1900),
            ("I5-14500", 2600),
            ("I7-13700", 2100),
        ]
        .into_iter()
        .find_map(|(key, value)| matches(&name, key).then_some(value))
    }

    /// 查表拿睿频;必须严格大于基础频率才算有效,否则宁可返回 None
    pub fn lookup(name: Option<&str>, base_mhz: Option<u32>) -> Option<u32> {
        let name = normalize(name?);
        TABLE.iter().find_map(|(key, max)| {
            matches(&name, key)
                .then_some(*max)
                .filter(|&max| base_mhz.is_none_or(|base| max > base))
        })
    }

    /// 关键字命中且后面不是字母数字才算命中
    fn matches(name: &str, key: &str) -> bool {
        let mut from = 0;
        while let Some(pos) = name[from..].find(key) {
            let start = from + pos;
            let end = start + key.len();
            let prefix = name[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            let boundary = name[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric());
            if prefix && boundary {
                return true;
            }
            from = end;
        }
        false
    }

    /// 大写、去掉商标与后缀噪声,只留型号可匹配的部分
    fn normalize(brand: &str) -> String {
        let mut s = brand.to_uppercase();
        // 先长后短,免得 "WITH RADEON GRAPHICS" 把 VEGA 那句拆坏
        for noise in [
            "WITH RADEON VEGA GRAPHICS",
            "WITH RADEON GRAPHICS",
            "(R)",
            "(TM)",
            "-CORE PROCESSOR",
            "PROCESSOR",
            "CPU",
            "-CORE",
        ] {
            s = s.replace(noise, " ");
        }
        // "@ 2.30GHZ" 之类的频率后缀没有型号信息
        let head = s.split('@').next().unwrap_or("");
        head.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn hit(name: &str, base: Option<u32>) -> Option<u32> {
            lookup(Some(name), base)
        }

        #[test]
        fn 常见型号能查到睿频() {
            assert_eq!(
                hit("Intel(R) Core(TM) Ultra 5 336H", Some(1900)),
                Some(4600)
            );
            assert_eq!(hit("Intel(R) Core(TM) i5-14500", Some(2600)), Some(5000));
            assert_eq!(hit("Intel(R) Core(TM) i7-1165G7", Some(2800)), Some(4700));
            assert_eq!(
                base_lookup(Some("AMD Ryzen 5 5600H with Radeon Graphics")),
                Some(3300)
            );
            assert_eq!(base_lookup(Some("AMD Ryzen 5 5600HS")), None);
            assert_eq!(
                hit("AMD Ryzen 5 5600H with Radeon Graphics", Some(3300)),
                Some(4200)
            );
            assert_eq!(
                hit("13th Gen Intel(R) Core(TM) i7-13700", Some(2100)),
                Some(5200)
            );
            assert_eq!(hit("Intel(R) Core(TM) Ultra 5 225", Some(3300)), Some(4900));
            assert_eq!(
                hit("Intel(R) Core(TM) Ultra 5 225H", Some(1700)),
                Some(4900)
            );
            assert_eq!(
                hit("13th Gen Intel(R) Core(TM) i5-13500H", Some(2600)),
                Some(4700)
            );
            assert_eq!(
                hit("Intel(R) Core(TM) i5-8259U CPU @ 2.30GHz", Some(2304)),
                Some(3800)
            );
        }

        #[test]
        fn 型号后缀不会串号() {
            // 台式 i5-13500(4.8)不能匹配成 i5-13500H(4.7)
            assert_eq!(
                hit("13th Gen Intel(R) Core(TM) i5-13500", Some(2500)),
                Some(4800)
            );
            // 5600 与 5600H / 5600G 互不干扰
            assert_eq!(
                hit("AMD Ryzen 5 5600 6-Core Processor", Some(3500)),
                Some(4400)
            );
            assert_eq!(
                hit("AMD Ryzen 5 5600G with Radeon Graphics", Some(3900)),
                Some(4400)
            );
        }

        #[test]
        fn 查不到或睿频不高于基础频率就留空() {
            assert_eq!(
                hit("Intel(R) Xeon(R) Silver 4210R CPU @ 2.40GHz", Some(2400)),
                None
            );
            assert_eq!(
                hit("AMD Ryzen 5 5600H with Radeon Graphics", Some(4200)),
                None
            );
            assert_eq!(
                hit("AMD Ryzen 5 5600H with Radeon Graphics", Some(9900)),
                None
            );
            assert_eq!(lookup(None, Some(3300)), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 标称频率当基础频率_最大频率只认睿频() {
        // AMD / 新 Intel 只有 WMI 的标称频率:它是基础频率,不能当最大频率
        assert_eq!(assign_frequencies(Some(3300), None), (None, None));
        // CPUID 0x16 给基础频率,EBX 明显更大时才算最大(睿频)
        assert_eq!(
            assign_frequencies(Some(3000), Some((2500, 5000))),
            (Some(2500), Some(5000))
        );
        // WMI 读不到时用 CPUID 兜底
        assert_eq!(
            assign_frequencies(None, Some((2500, 5000))),
            (Some(2500), Some(5000))
        );
        // 新平台 EBX 为 0 或等于基础频率:只报基础频率,最大频率留空
        assert_eq!(
            assign_frequencies(Some(2100), Some((2100, 0))),
            (Some(2100), None)
        );
        assert_eq!(
            assign_frequencies(Some(2100), Some((2100, 2100))),
            (Some(2100), None)
        );
        assert_eq!(
            assign_frequencies(None, Some((3300, 0))),
            (Some(3300), None)
        );
        // 明显异常的值不当作有效频率
        assert_eq!(assign_frequencies(Some(0), Some((0, 0))), (None, None));
        assert_eq!(
            assign_frequencies(None, Some((0, 4800))),
            (None, Some(4800))
        );
        assert_eq!(assign_frequencies(Some(99_999), None), (None, None));
    }
}
