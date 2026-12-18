use serde::{Deserialize, Serialize};

use crate::CollectError;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SerialInfo {
    /// SMBIOS system UUID, used as an identity signal rather than a replaceable part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_uuid: Option<String>,
    pub computer: Option<DeviceSerial>,
    pub motherboard: Option<DeviceSerial>,
    pub bios: Option<DeviceSerial>,
    pub disks: Vec<DeviceSerial>,
    pub memory: Vec<DeviceSerial>,
    pub displays: Vec<DeviceSerial>,
    pub errors: Vec<CollectError>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collection_status: Vec<crate::CollectionStatus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub serial_evidence: Vec<SerialEvidence>,
    pub collected_at: String,
    pub elapsed_ms: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SerialEvidence {
    pub section: String,
    pub source: String,
    pub serial: String,
    pub selected: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DeviceSerial {
    pub name: Option<String>,
    pub serial: Option<String>,
}

pub fn collect_serials() -> SerialInfo {
    #[cfg(windows)]
    {
        crate::win::collect_serial_info()
    }
    #[cfg(not(windows))]
    {
        SerialInfo {
            errors: vec![CollectError {
                section: "全部".into(),
                message: "当前只支持 Windows".into(),
            }],
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HardwareInfo;

    #[test]
    fn 序列号独立序列化() {
        let info = SerialInfo {
            motherboard: Some(DeviceSerial {
                name: Some("Test Board".into()),
                serial: Some("TEST-SERIAL".into()),
            }),
            ..Default::default()
        };
        let value = serde_json::to_value(info).unwrap();
        assert_eq!(value["motherboard"]["serial"], "TEST-SERIAL");
    }

    #[test]
    fn 普通配置不包含序列号() {
        let value = serde_json::to_value(HardwareInfo::default()).unwrap();
        let text = value.to_string();
        assert!(!text.contains("TEST-SERIAL"));
        assert!(value.get("serials").is_none());
        assert!(value["motherboard"].get("serial").is_none());
        assert!(value["disks"][0].is_null());
    }
}
