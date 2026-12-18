use furnace_protocol::{ConnectivityObservation, TelemetrySummary};
use serde::{Deserialize, Serialize};
use std::path::Path;

const LIMIT: usize = 720;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Default, Serialize, Deserialize)]
pub struct Pending {
    #[serde(default)]
    pub summaries: Vec<TelemetrySummary>,
    #[serde(default)]
    pub connectivity: Vec<ConnectivityObservation>,
}

impl Pending {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let path = dir.join("telemetry-pending.json");
        let metadata = match std::fs::metadata(&path) {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(error.to_string()),
        };
        if metadata.len() > MAX_FILE_BYTES {
            return Err("补传缓存超过大小限制".into());
        }
        let mut pending: Self =
            serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|_| "补传缓存格式无效")?;
        pending.prune();
        Ok(pending)
    }
    pub fn prune(&mut self) {
        let now = chrono::Utc::now();
        let valid = |value: &str| {
            chrono::DateTime::parse_from_rfc3339(value).is_ok_and(|time| {
                time >= now - chrono::Duration::hours(24)
                    && time <= now + chrono::Duration::minutes(5)
            })
        };
        self.summaries.retain(|item| {
            valid(&item.collected_at)
                && item.cpu_percent.is_finite()
                && (0.0..=100.0).contains(&item.cpu_percent)
                && item.memory_percent.is_finite()
                && (0.0..=100.0).contains(&item.memory_percent)
        });
        self.connectivity.retain(|item| valid(&item.observed_at));
        if self.summaries.len() > LIMIT {
            self.summaries.drain(..self.summaries.len() - LIMIT);
        }
        if self.connectivity.len() > LIMIT {
            self.connectivity.drain(..self.connectivity.len() - LIMIT);
        }
    }
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if data.len() as u64 > MAX_FILE_BYTES {
            return Err("补传缓存超过大小限制".into());
        }
        let temporary = dir.join("telemetry-pending.tmp");
        let target = dir.join("telemetry-pending.json");
        std::fs::write(&temporary, data).map_err(|e| e.to_string())?;
        std::fs::rename(&temporary, &target).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_expires_old_samples_and_survives_restart() {
        let dir = std::env::temp_dir().join(format!("furnace-buffer-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = chrono::Utc::now();
        let mut pending = Pending {
            summaries: vec![
                TelemetrySummary {
                    collected_at: (now - chrono::Duration::hours(25)).to_rfc3339(),
                    cpu_percent: 1.0,
                    memory_percent: 2.0,
                },
                TelemetrySummary {
                    collected_at: now.to_rfc3339(),
                    cpu_percent: 3.0,
                    memory_percent: 4.0,
                },
            ],
            connectivity: Vec::new(),
        };
        pending.prune();
        pending.save(&dir).unwrap();
        pending.save(&dir).unwrap();
        let loaded = Pending::load(&dir).unwrap();
        assert_eq!(loaded.summaries.len(), 1);
        assert_eq!(loaded.summaries[0].cpu_percent, 3.0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
