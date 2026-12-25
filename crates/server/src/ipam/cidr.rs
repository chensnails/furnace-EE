use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// 无外部依赖的 CIDR 计算：解析、网段归属、重叠判断、主机与子网枚举。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cidr {
    address: IpAddr,
    prefix: u8,
}

impl Cidr {
    /// 解析 CIDR 或单个 IP。非严格模式会抹掉主机位（与 Python `ip_network(strict=False)` 一致）。
    pub fn parse(input: &str) -> Result<Self, String> {
        let text = input.trim();
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };
        let address: IpAddr = address
            .parse()
            .map_err(|_| "CIDR 或 IP 地址无效".to_string())?;
        let max = Self::max_prefix_for(address);
        let prefix = match prefix {
            Some(value) => value
                .parse::<u8>()
                .map_err(|_| "CIDR 前缀长度无效".to_string())?,
            None => max,
        };
        if prefix > max {
            return Err("CIDR 前缀长度超出地址位数".into());
        }
        Ok(Self {
            address: mask_address(address, prefix),
            prefix,
        })
    }

    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    pub fn address(&self) -> IpAddr {
        self.address
    }

    pub fn max_prefix_for(address: IpAddr) -> u8 {
        if address.is_ipv4() { 32 } else { 128 }
    }

    pub fn max_prefix(&self) -> u8 {
        Self::max_prefix_for(self.address)
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        match (self.address, address) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                prefix_mask_v4(self.prefix) & u32::from(net)
                    == prefix_mask_v4(self.prefix) & u32::from(ip)
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                prefix_mask_v6(self.prefix) & u128::from(net)
                    == prefix_mask_v6(self.prefix) & u128::from(ip)
            }
            _ => false,
        }
    }

    pub fn contains_cidr(&self, other: &Cidr) -> bool {
        self.address.is_ipv4() == other.address.is_ipv4()
            && self.prefix <= other.prefix
            && self.contains(other.address)
    }

    pub fn overlaps(&self, other: &Cidr) -> bool {
        self.contains_cidr(other) || other.contains_cidr(self)
    }

    /// 关系判定：`self` 包含 `other` 为 contains，被包含为 contained，无交集为 disjoint。
    pub fn relationship(&self, other: &Cidr) -> &'static str {
        if self.contains_cidr(other) {
            "contains"
        } else if other.contains_cidr(self) {
            "contained"
        } else {
            "disjoint"
        }
    }

    /// 可用主机地址；语义对齐 Python `ipaddress.hosts()`，并限制生成数量。
    pub fn hosts(&self, limit: usize) -> (Vec<IpAddr>, bool) {
        let (first, last, total) = match self.address {
            IpAddr::V4(address) => {
                let network = u128::from(u32::from(address));
                let size = 1_u128 << (32 - self.prefix);
                let last = network + size - 1;
                let (start, end) = if self.prefix >= 31 {
                    (network, last)
                } else {
                    (network + 1, last - 1)
                };
                (
                    start,
                    end,
                    size.saturating_sub(if self.prefix >= 31 { 0 } else { 2 }),
                )
            }
            IpAddr::V6(address) => {
                let network = u128::from(address);
                if self.prefix >= 128 {
                    // /128 仅一个地址，Python 的 range(network+1, broadcast+1) 为空。
                    (network, network, 0)
                } else if self.prefix == 0 {
                    // /0 覆盖整个 IPv6 空间，总长度无法用 u128 表示，只枚举前 limit 个。
                    (network.saturating_add(1), u128::MAX, u128::MAX)
                } else {
                    let size = 1_u128 << (128 - self.prefix);
                    let last = network + (size - 1);
                    // IPv6 仅排除首个地址（Subnet-Router 任播），末地址仍可分配。
                    (network + 1, last, size - 1)
                }
            }
        };
        let truncated = total > limit as u128;
        let count = if truncated { limit } else { total as usize };
        let mut hosts = Vec::with_capacity(count);
        for offset in 0..count {
            let value = first.saturating_add(offset as u128);
            if value > last {
                break;
            }
            hosts.push(match self.address {
                IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::from(value as u32)),
                IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::from(value)),
            });
        }
        (hosts, truncated)
    }

    /// 按新前缀切分子网，最多返回 `limit` 个。
    pub fn subnets(&self, new_prefix: u8, limit: usize) -> Result<(Vec<Cidr>, bool), String> {
        if new_prefix < self.prefix || new_prefix > self.max_prefix() {
            return Err("新前缀长度无效".into());
        }
        let bits = new_prefix - self.prefix;
        // 只需要判断子网数量是否超过上限，避免 1<<128 溢出。
        let (total, truncated) = if bits >= 63 || (1_u128 << bits) > limit as u128 {
            (limit as u128 + 1, true)
        } else {
            (1_u128 << bits, false)
        };
        let count = if truncated { limit } else { total as usize };
        let host_bits = self.max_prefix() - new_prefix;
        let step = if host_bits >= 128 {
            0
        } else {
            1_u128 << host_bits
        };
        let base = match self.address {
            IpAddr::V4(address) => u128::from(u32::from(address)),
            IpAddr::V6(address) => u128::from(address),
        };
        let mut result = Vec::with_capacity(count);
        for index in 0..count {
            let value = base + (index as u128) * step;
            let address = match self.address {
                IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::from(value as u32)),
                IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::from(value)),
            };
            result.push(Cidr {
                address,
                prefix: new_prefix,
            });
        }
        Ok((result, truncated))
    }
}

impl std::fmt::Display for Cidr {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}/{}", self.address, self.prefix)
    }
}

fn mask_address(address: IpAddr, prefix: u8) -> IpAddr {
    match address {
        IpAddr::V4(ip) => IpAddr::V4(Ipv4Addr::from(prefix_mask_v4(prefix) & u32::from(ip))),
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from(prefix_mask_v6(prefix) & u128::from(ip))),
    }
}

fn prefix_mask_v4(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    }
}

fn prefix_mask_v6(prefix: u8) -> u128 {
    if prefix == 0 {
        0
    } else {
        u128::MAX << (128 - prefix)
    }
}

/// IP 排序键：IPv4 在前、IPv6 在后，非法值排最后。
pub fn sort_key(address: &str) -> (u8, u128) {
    match address.trim().parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => (4, u128::from(u32::from(ip))),
        Ok(IpAddr::V6(ip)) => (6, u128::from(ip)),
        Err(_) => (99, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 解析并规范化主机位() {
        let cidr = Cidr::parse("10.0.0.1/23").unwrap();
        assert_eq!(cidr.to_string(), "10.0.0.0/23");
        assert_eq!(cidr.prefix(), 23);
        assert!(Cidr::parse("10.0.0.0/33").is_err());
        assert_eq!(Cidr::parse("10.0.0.7").unwrap().to_string(), "10.0.0.7/32");
        assert_eq!(
            Cidr::parse("2001:db8::1/64").unwrap().to_string(),
            "2001:db8::/64"
        );
    }

    #[test]
    fn 包含与重叠判断() {
        let a = Cidr::parse("10.100.20.0/23").unwrap();
        let b = Cidr::parse("10.100.21.0/24").unwrap();
        let c = Cidr::parse("10.100.22.0/24").unwrap();
        assert!(a.contains("10.100.21.5".parse().unwrap()));
        assert!(!a.contains("10.100.22.5".parse().unwrap()));
        assert!(a.contains_cidr(&b));
        assert_eq!(a.relationship(&b), "contains");
        assert_eq!(b.relationship(&a), "contained");
        assert!(a.overlaps(&b));
        assert!(!a.overlaps(&c));
        assert_eq!(a.relationship(&c), "disjoint");
    }

    #[test]
    fn 主机枚举语义对齐_python() {
        let (hosts, truncated) = Cidr::parse("10.0.0.0/30").unwrap().hosts(4094);
        let text: Vec<String> = hosts.iter().map(ToString::to_string).collect();
        assert_eq!(text, vec!["10.0.0.1", "10.0.0.2"]);
        assert!(!truncated);
        let (hosts, _) = Cidr::parse("10.0.0.0/31").unwrap().hosts(4094);
        assert_eq!(hosts.len(), 2);
        let (hosts, truncated) = Cidr::parse("10.0.0.0/19").unwrap().hosts(4094);
        assert_eq!(hosts.len(), 4094);
        assert!(truncated);
        let (hosts, truncated) = Cidr::parse("10.100.32.0/20").unwrap().hosts(4094);
        assert_eq!(hosts.len(), 4094);
        assert!(!truncated);
        let (hosts, _) = Cidr::parse("2001:db8::/126").unwrap().hosts(4094);
        let text: Vec<String> = hosts.iter().map(ToString::to_string).collect();
        assert_eq!(text, vec!["2001:db8::1", "2001:db8::2", "2001:db8::3"]);
        let (hosts, _) = Cidr::parse("10.0.0.0/32").unwrap().hosts(4094);
        assert_eq!(hosts.len(), 1);
    }

    #[test]
    fn 子网划分() {
        let parent = Cidr::parse("192.168.1.0/24").unwrap();
        let (subnets, truncated) = parent.subnets(26, 256).unwrap();
        assert_eq!(subnets.len(), 4);
        assert!(!truncated);
        assert_eq!(subnets[0].to_string(), "192.168.1.0/26");
        assert_eq!(subnets[3].to_string(), "192.168.1.192/26");
        assert!(parent.subnets(23, 256).is_err());
        let (subnets, truncated) = Cidr::parse("10.0.0.0/16")
            .unwrap()
            .subnets(24, 255)
            .unwrap();
        assert_eq!(subnets.len(), 255);
        assert!(truncated);
        let (subnets, truncated) = Cidr::parse("10.0.0.0/8").unwrap().subnets(24, 256).unwrap();
        assert_eq!(subnets.len(), 256);
        assert!(truncated);
    }

    #[test]
    fn 排序键_数值而非字典序() {
        let mut list = vec!["10.0.0.10", "10.0.0.2", "10.0.0.1"];
        list.sort_by_key(|item| sort_key(item));
        assert_eq!(list, vec!["10.0.0.1", "10.0.0.2", "10.0.0.10"]);
    }
}
