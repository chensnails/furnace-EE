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

fn macs(payload: &UploadPayload) -> BTreeSet<String> {
    payload
        .hardware
        .network
        .iter()
        .filter_map(|adapter| {
            let name = adapter.name.as_deref()?.to_ascii_lowercase();
            if [
                "virtual",
                "vmware",
                "hyper-v",
                "bluetooth",
                "loopback",
                "tunnel",
                "tunneling",
                "pseudo",
                "virtualbox",
                "wsl",
                "docker",
                "虚拟",
            ]
            .iter()
            .any(|term| name.contains(term))
            {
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
    pair(
        a.serials
            .computer
            .as_ref()
            .and_then(|v| v.serial.as_deref()),
        b.serials
            .computer
            .as_ref()
            .and_then(|v| v.serial.as_deref()),
    ) || pair(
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
pub fn score(a: &UploadPayload, b: &UploadPayload) -> Option<u16> {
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
    } else if board_match {
        40
    } else {
        0
    };
    if system_match && board_match {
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
    if !(system_match || board_match) || !mac_match {
        return None;
    }
    Some(score)
}
