//! 保守的设备身份比对。MAC、主机名与型号只能辅助，不能单独建立关联。
use furnace_protocol::UploadPayload;
use std::collections::BTreeSet;

fn serial(value: Option<&str>) -> Option<String> {
    let value: String = value?
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if value.len() < 5
        || value.chars().all(|c| c == value.chars().next().unwrap())
        || [
            "TOBEFILLEDBYOEM",
            "DEFAULTSTRING",
            "SYSTEMSERIALNUMBER",
            "SYSTEMPRODUCTNAME",
            "NOTAVAILABLE",
            "NOTSPECIFIED",
            "NOTAPPLICABLE",
            "UNKNOWN",
            "NONE",
            "123456789",
            "1234567890",
            "0123456789",
        ]
        .contains(&value.as_str())
    {
        return None;
    }
    Some(value)
}

fn uuid(value: Option<&str>) -> Option<String> {
    let value: String = value?
        .chars()
        .filter(|c| *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if value.len() != 32
        || !value.chars().all(|c| c.is_ascii_hexdigit())
        || value.chars().all(|c| c == '0')
        || value.chars().all(|c| c == 'F')
    {
        return None;
    }
    Some(value)
}

fn macs(payload: &UploadPayload) -> BTreeSet<String> {
    payload
        .hardware
        .network
        .iter()
        .filter_map(|adapter| {
            let name = adapter.name.as_deref()?.trim().to_ascii_lowercase();
            let allowed = ["以太网", "ethernet", "wlan", "wi-fi"].contains(&name.as_str());
            if !allowed {
                return None;
            }
            let raw = adapter.mac_address.as_deref()?;
            let value: String = raw
                .chars()
                .filter(|c| c.is_ascii_hexdigit())
                .map(|c| c.to_ascii_uppercase())
                .collect();
            if value.len() != 12
                || value.chars().all(|c| c == '0')
                || value.chars().all(|c| c == 'F')
            {
                return None;
            }
            let first = u8::from_str_radix(&value[..2], 16).ok()?;
            if first & 0x03 != 0 {
                return None;
            }
            Some(value)
        })
        .collect()
}

fn same(left: Option<&str>, right: Option<&str>) -> bool {
    left.zip(right)
        .is_some_and(|(a, b)| !a.trim().is_empty() && a.trim().eq_ignore_ascii_case(b.trim()))
}

pub fn shares_strong(a: &UploadPayload, b: &UploadPayload) -> bool {
    let pair = |left: Option<&str>, right: Option<&str>| {
        serial(left).zip(serial(right)).is_some_and(|(x, y)| x == y)
    };
    (uuid(a.serials.system_uuid.as_deref())
        .zip(uuid(b.serials.system_uuid.as_deref()))
        .is_some_and(|(x, y)| x == y))
        || pair(
            a.serials
                .computer
                .as_ref()
                .and_then(|v| v.serial.as_deref()),
            b.serials
                .computer
                .as_ref()
                .and_then(|v| v.serial.as_deref()),
        )
        || pair(
            a.serials
                .motherboard
                .as_ref()
                .and_then(|v| v.serial.as_deref()),
            b.serials
                .motherboard
                .as_ref()
                .and_then(|v| v.serial.as_deref()),
        )
}

/// 自动关联需要整机 SN 或主板 SN，与另一种独立标识共同支持；冲突时不自动关联。
pub fn review_evidence(
    a: &UploadPayload,
    b: &UploadPayload,
) -> Option<(Vec<&'static str>, Vec<&'static str>)> {
    let mut matched = Vec::new();
    let mut conflicts = Vec::new();
    let mut compare = |label, x: Option<String>, y: Option<String>| {
        if let Some((x, y)) = x.zip(y) {
            if x == y {
                matched.push(label);
            } else {
                conflicts.push(label);
            }
        }
    };
    compare(
        "system_uuid",
        uuid(a.serials.system_uuid.as_deref()),
        uuid(b.serials.system_uuid.as_deref()),
    );
    compare(
        "system_serial",
        serial(
            a.serials
                .computer
                .as_ref()
                .and_then(|v| v.serial.as_deref()),
        ),
        serial(
            b.serials
                .computer
                .as_ref()
                .and_then(|v| v.serial.as_deref()),
        ),
    );
    compare(
        "board_serial",
        serial(
            a.serials
                .motherboard
                .as_ref()
                .and_then(|v| v.serial.as_deref()),
        ),
        serial(
            b.serials
                .motherboard
                .as_ref()
                .and_then(|v| v.serial.as_deref()),
        ),
    );
    let strong = !matched.is_empty();
    let mac = !macs(a).is_disjoint(&macs(b));
    if mac {
        matched.push("mac");
    }
    let host = same(
        a.hardware.os.as_ref().and_then(|v| v.hostname.as_deref()),
        b.hardware.os.as_ref().and_then(|v| v.hostname.as_deref()),
    );
    if host {
        matched.push("hostname");
    }
    let model = a
        .hardware
        .computer
        .as_ref()
        .zip(b.hardware.computer.as_ref())
        .is_some_and(|(x, y)| {
            same(x.manufacturer.as_deref(), y.manufacturer.as_deref())
                && same(x.model.as_deref(), y.model.as_deref())
        });
    if model {
        matched.push("model");
    }
    if strong || (mac && (host || model)) {
        Some((matched, conflicts))
    } else {
        None
    }
}

pub fn score(a: &UploadPayload, b: &UploadPayload) -> Option<u16> {
    let uuid_a = uuid(a.serials.system_uuid.as_deref());
    let uuid_b = uuid(b.serials.system_uuid.as_deref());
    if uuid_a
        .as_ref()
        .zip(uuid_b.as_ref())
        .is_some_and(|(a, b)| a != b)
    {
        return None;
    }
    let uuid_match = uuid_a.zip(uuid_b).is_some_and(|(a, b)| a == b);
    let system_a = serial(
        a.serials
            .computer
            .as_ref()
            .and_then(|v| v.serial.as_deref()),
    );
    let system_b = serial(
        b.serials
            .computer
            .as_ref()
            .and_then(|v| v.serial.as_deref()),
    );
    let board_a = serial(
        a.serials
            .motherboard
            .as_ref()
            .and_then(|v| v.serial.as_deref()),
    );
    let board_b = serial(
        b.serials
            .motherboard
            .as_ref()
            .and_then(|v| v.serial.as_deref()),
    );
    if system_a
        .as_ref()
        .zip(system_b.as_ref())
        .is_some_and(|(x, y)| x != y)
        || board_a
            .as_ref()
            .zip(board_b.as_ref())
            .is_some_and(|(x, y)| x != y)
    {
        return None;
    }
    let system_match = system_a
        .as_ref()
        .zip(system_b.as_ref())
        .is_some_and(|(x, y)| x == y);
    let board_match = board_a
        .as_ref()
        .zip(board_b.as_ref())
        .is_some_and(|(x, y)| x == y);
    let mac_match = !macs(a).is_disjoint(&macs(b));
    let host_match = same(
        a.hardware.os.as_ref().and_then(|v| v.hostname.as_deref()),
        b.hardware.os.as_ref().and_then(|v| v.hostname.as_deref()),
    );
    let model_match = same(
        a.hardware
            .computer
            .as_ref()
            .and_then(|v| v.model.as_deref()),
        b.hardware
            .computer
            .as_ref()
            .and_then(|v| v.model.as_deref()),
    );
    let mut score = if system_match {
        60
    } else if uuid_match {
        50
    } else if board_match {
        40
    } else {
        0
    };
    if (system_match as u8 + board_match as u8 + uuid_match as u8) >= 2 {
        score += 25;
    }
    if mac_match {
        score += 25;
    }
    if host_match {
        score += 10;
    }
    if model_match
        && same(
            a.hardware
                .computer
                .as_ref()
                .and_then(|v| v.manufacturer.as_deref()),
            b.hardware
                .computer
                .as_ref()
                .and_then(|v| v.manufacturer.as_deref()),
        )
    {
        score += 10;
    }
    if !(system_match || board_match || uuid_match) || !mac_match {
        return None;
    }
    Some(score)
}

#[cfg(test)]
mod uuid_tests {
    use super::uuid;
    #[test]
    fn validates_uuid_without_accepting_placeholders() {
        assert_eq!(
            uuid(Some("ABCDEF12-3456-7890-ABCD-EF1234567890")).as_deref(),
            Some("ABCDEF1234567890ABCDEF1234567890")
        );
        assert!(uuid(Some("00000000-0000-0000-0000-000000000000")).is_none());
        assert!(uuid(Some("FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF")).is_none());
        assert!(uuid(Some("xyz")).is_none());
    }
}

#[cfg(test)]
mod adapter_tests {
    use super::*;
    use hwinfo::NetAdapter;
    #[test]
    fn mac_identity_only_uses_ethernet_and_wlan_interface_names() {
        let mut payload = UploadPayload {
            schema_version: furnace_protocol::SCHEMA_VERSION,
            client_id: "test".into(),
            app_version: "1.0.6".into(),
            client_kind: furnace_protocol::ClientKind::Probe,
            hardware: hwinfo::HardwareInfo::default(),
            serials: hwinfo::SerialInfo::default(),
        };
        let names = [
            "以太网",
            "以太网 2",
            "Ethernet 3",
            "WLAN",
            "WLAN 4",
            "Wi-Fi",
            "vEthernet (WSL)",
            "本地连接* 1",
            "Bluetooth Network Connection",
            "VMware Network Adapter VMnet1",
            "Ethernet Virtual",
            "WLAN bridge",
            "WLAN 2",
            "Ethernet 2",
            "Wi-Fi 2",
        ];
        for (i, name) in names.iter().enumerate() {
            payload.hardware.network.push(NetAdapter {
                name: Some((*name).into()),
                mac_address: Some(format!("00:11:22:33:44:{i:02X}")),
                ..Default::default()
            });
        }
        let found = macs(&payload);
        assert_eq!(found.len(), 3);
        assert!(found.contains("001122334400"));
        assert!(found.contains("001122334405"));
        assert!(found.contains("001122334403"));
        assert!(!found.contains("001122334401"));
        assert!(!found.contains("001122334402"));
        assert!(!found.contains("001122334404"));
        assert!(!found.contains("001122334406"));
        assert!(!found.contains("00112233440C"));
        assert!(!found.contains("00112233440D"));
        assert!(!found.contains("00112233440E"));
    }
}
