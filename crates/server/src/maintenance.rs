//! 数据保留与自动备份：每日清理过期遥测/快照，并把数据库一致性备份到数据卷、轮转保留份数。
//!
//! 配置通过环境变量控制（均可留空使用默认值）：
//! - `FURNACE_TELEMETRY_RETENTION_DAYS`：遥测保留天数，默认 90；0 表示不清理
//! - `FURNACE_SNAPSHOT_RETENTION_DAYS`：快照保留天数，默认 365；0 表示不清理
//! - `FURNACE_NMS_METRICS_RETENTION_DAYS`：NMS 接口/设备指标采样保留天数，默认 30；0 表示不清理
//! - `FURNACE_BACKUP_KEEP`：自动备份保留份数，默认 5；0 表示不自动备份
//! - `FURNACE_BACKUP_DIR`：备份目录，默认 `<数据库目录>/backups`
//!
//! 只轮转 `furnace-server-auto-` 前缀的自动备份；手工命名或部署前备份不在管理范围内。

use crate::api::AppState;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};
use std::time::Duration as StdDuration;

const DEFAULT_TELEMETRY_RETENTION_DAYS: i64 = 90;
const DEFAULT_SNAPSHOT_RETENTION_DAYS: i64 = 365;
const DEFAULT_NMS_METRICS_RETENTION_DAYS: i64 = 30;
const DEFAULT_BACKUP_KEEP: usize = 5;
const AUTO_BACKUP_PREFIX: &str = "furnace-server-auto-";
const RUN_INTERVAL_SECONDS: u64 = 24 * 3600;
const FIRST_RUN_DELAY_SECONDS: u64 = 60;

#[derive(Debug, Clone)]
pub struct MaintenancePolicy {
    pub telemetry_retention_days: i64,
    pub snapshot_retention_days: i64,
    pub nms_metrics_retention_days: i64,
    pub backup_keep: usize,
    pub backup_dir: Option<PathBuf>,
}

impl MaintenancePolicy {
    pub fn from_env() -> Self {
        fn days(name: &str, default: i64) -> i64 {
            std::env::var(name)
                .ok()
                .and_then(|value| value.trim().parse::<i64>().ok())
                .filter(|value| *value >= 0)
                .unwrap_or(default)
        }
        Self {
            telemetry_retention_days: days(
                "FURNACE_TELEMETRY_RETENTION_DAYS",
                DEFAULT_TELEMETRY_RETENTION_DAYS,
            ),
            snapshot_retention_days: days(
                "FURNACE_SNAPSHOT_RETENTION_DAYS",
                DEFAULT_SNAPSHOT_RETENTION_DAYS,
            ),
            nms_metrics_retention_days: days(
                "FURNACE_NMS_METRICS_RETENTION_DAYS",
                DEFAULT_NMS_METRICS_RETENTION_DAYS,
            ),
            backup_keep: std::env::var("FURNACE_BACKUP_KEEP")
                .ok()
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(DEFAULT_BACKUP_KEEP),
            backup_dir: std::env::var("FURNACE_BACKUP_DIR")
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct MaintenanceReport {
    pub telemetry_deleted: usize,
    pub snapshots_deleted: usize,
    pub nms_metrics_deleted: usize,
    pub backup_file: Option<String>,
    pub backup_skipped: bool,
    pub backups_removed: usize,
}

fn cutoff(days: i64, now: DateTime<Utc>) -> String {
    (now - Duration::days(days)).to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// 删除超过保留期的遥测与快照，返回删除行数。快照按上传时间、遥测按接收时间计算。
pub fn purge_expired(
    db: &Connection,
    policy: &MaintenancePolicy,
    now: DateTime<Utc>,
) -> Result<(usize, usize, usize), String> {
    let telemetry_deleted = if policy.telemetry_retention_days > 0 {
        db.execute(
            "DELETE FROM telemetry WHERE julianday(received_at) < julianday(?1)",
            params![cutoff(policy.telemetry_retention_days, now)],
        )
        .map_err(|error| error.to_string())?
    } else {
        0
    };
    let snapshots_deleted = if policy.snapshot_retention_days > 0 {
        db.execute(
            "DELETE FROM snapshots WHERE julianday(uploaded_at) < julianday(?1)",
            params![cutoff(policy.snapshot_retention_days, now)],
        )
        .map_err(|error| error.to_string())?
    } else {
        0
    };
    let nms_metrics_deleted = if policy.nms_metrics_retention_days > 0 {
        let cutoff_text = cutoff(policy.nms_metrics_retention_days, now);
        let interface_samples = db
            .execute(
                "DELETE FROM nms_interface_samples WHERE julianday(sampled_at) < julianday(?1)",
                params![cutoff_text],
            )
            .map_err(|error| error.to_string())?;
        let device_samples = db
            .execute(
                "DELETE FROM nms_device_samples WHERE julianday(sampled_at) < julianday(?1)",
                params![cutoff_text],
            )
            .map_err(|error| error.to_string())?;
        interface_samples + device_samples
    } else {
        0
    };
    if telemetry_deleted + snapshots_deleted + nms_metrics_deleted > 0 {
        // 把删除产生的旧 WAL 页截断；失败不阻断维护任务。
        let _ = db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }
    Ok((telemetry_deleted, snapshots_deleted, nms_metrics_deleted))
}

fn main_database_path(db: &Connection) -> Result<PathBuf, String> {
    let mut statement = db
        .prepare("PRAGMA database_list")
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })
        .map_err(|error| error.to_string())?;
    for row in rows {
        let (name, file) = row.map_err(|error| error.to_string())?;
        if name == "main" && !file.is_empty() {
            return Ok(PathBuf::from(file));
        }
    }
    Err("数据库为内存实例，无法自动备份".into())
}

fn backup_directory(db: &Connection, policy: &MaintenancePolicy) -> Result<PathBuf, String> {
    if let Some(dir) = &policy.backup_dir {
        return Ok(dir.clone());
    }
    let db_path = main_database_path(db)?;
    let parent = db_path.parent().unwrap_or_else(|| Path::new("."));
    Ok(parent.join("backups"))
}

fn auto_backup_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with(AUTO_BACKUP_PREFIX) && name.ends_with(".db")
                    })
        })
        .collect();
    files.sort();
    files
}

/// 只保留最近 `keep` 份自动备份；手工命名/部署前备份不在此函数管理范围内。
pub fn rotate_backups(dir: &Path, keep: usize) -> usize {
    let files = auto_backup_files(dir);
    let remove_count = files.len().saturating_sub(keep);
    let mut removed = 0;
    for path in files.into_iter().take(remove_count) {
        if std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn backup_database(
    db: &Connection,
    dir: &Path,
    now: DateTime<Utc>,
) -> Result<Option<PathBuf>, String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("无法创建备份目录 {}：{error}", dir.display()))?;
    let day = now.format("%Y%m%d").to_string();
    let day_prefix = format!("{AUTO_BACKUP_PREFIX}{day}");
    // 同一天内多次重启容器不重复备份，避免每次重启都占一份数据库大小。
    if auto_backup_files(dir).iter().any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(&day_prefix))
    }) {
        return Ok(None);
    }
    let final_path = dir.join(format!("{day_prefix}-{}.db", now.format("%H%M%S")));
    let tmp_path = final_path.with_extension("db.tmp");
    let _ = std::fs::remove_file(&tmp_path);
    let target = tmp_path.to_string_lossy().replace('\'', "''");
    // VACUUM INTO 生成一致性快照且不修改源库；先写临时文件再重命名，失败时不留半成品。
    db.execute_batch(&format!("VACUUM INTO '{target}'"))
        .map_err(|error| format!("数据库备份失败：{error}"))?;
    std::fs::rename(&tmp_path, &final_path).map_err(|error| {
        let _ = std::fs::remove_file(&tmp_path);
        format!("备份文件落盘失败：{error}")
    })?;
    Ok(Some(final_path))
}

pub fn run_daily(
    db: &Connection,
    policy: &MaintenancePolicy,
    now: DateTime<Utc>,
) -> Result<MaintenanceReport, String> {
    let (telemetry_deleted, snapshots_deleted, nms_metrics_deleted) =
        purge_expired(db, policy, now)?;
    let mut report = MaintenanceReport {
        telemetry_deleted,
        snapshots_deleted,
        nms_metrics_deleted,
        ..Default::default()
    };
    if policy.backup_keep > 0 {
        let dir = backup_directory(db, policy)?;
        report.backup_file = backup_database(db, &dir, now)?.map(|path| path.display().to_string());
        report.backup_skipped = report.backup_file.is_none();
        report.backups_removed = rotate_backups(&dir, policy.backup_keep);
    }
    Ok(report)
}

/// 启动后 60 秒执行首次维护（同日重启自动跳过备份），之后每 24 小时执行一次。
pub fn start_scheduler(state: AppState) {
    let policy = MaintenancePolicy::from_env();
    if policy.telemetry_retention_days == 0
        && policy.snapshot_retention_days == 0
        && policy.nms_metrics_retention_days == 0
        && policy.backup_keep == 0
    {
        return;
    }
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(StdDuration::from_secs(FIRST_RUN_DELAY_SECONDS)).await;
            let state = state.clone();
            let policy = policy.clone();
            let outcome =
                tokio::task::spawn_blocking(move || -> Result<MaintenanceReport, String> {
                    let db = state
                        .database
                        .lock()
                        .map_err(|_| "数据库锁已失效".to_string())?;
                    run_daily(&db, &policy, Utc::now())
                })
                .await;
            match outcome {
                Ok(Ok(report)) => {
                    if report.telemetry_deleted > 0
                        || report.snapshots_deleted > 0
                        || report.nms_metrics_deleted > 0
                        || report.backup_file.is_some()
                        || report.backups_removed > 0
                    {
                        eprintln!(
                            "数据维护完成：清理遥测 {} 条、快照 {} 条、NMS 指标 {} 条；自动备份 {}；轮转删除 {} 份",
                            report.telemetry_deleted,
                            report.snapshots_deleted,
                            report.nms_metrics_deleted,
                            report.backup_file.as_deref().unwrap_or("当日已存在，跳过"),
                            report.backups_removed
                        );
                    }
                }
                Ok(Err(error)) => eprintln!("数据维护失败：{error}"),
                Err(error) => eprintln!("数据维护任务异常：{error}"),
            }
            tokio::time::sleep(StdDuration::from_secs(RUN_INTERVAL_SECONDS)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn 清理仅删除超过保留期的遥测与快照() {
        let temp = tempfile::tempdir().unwrap();
        let db = crate::db::open(&temp.path().join("test.db")).unwrap();
        db.execute(
            "INSERT INTO clients(client_id,hostname,first_seen,last_seen) VALUES('c1','pc','now','now')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO telemetry(client_id,agent_version,collected_at,received_at,payload_json)
             VALUES('c1','1','old','2026-01-01T00:00:00Z','{}'),('c1','1','new','2026-12-20T00:00:00Z','{}')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO snapshots(client_id,app_version,schema_version,uploaded_at,payload_json,payload_hash,changes_json)
             VALUES('c1','1',1,'2025-01-01T00:00:00Z','{}','h1','[]'),('c1','1',1,'2026-12-20T00:00:00Z','{}','h2','[]')",
            [],
        )
        .unwrap();
        let policy = MaintenancePolicy {
            telemetry_retention_days: 30,
            snapshot_retention_days: 365,
            nms_metrics_retention_days: 30,
            backup_keep: 0,
            backup_dir: None,
        };
        let report = run_daily(&db, &policy, at("2026-12-24T00:00:00Z")).unwrap();
        assert_eq!(report.telemetry_deleted, 1);
        assert_eq!(report.snapshots_deleted, 1);
        let telemetry: i64 = db
            .query_row("SELECT count(*) FROM telemetry", [], |row| row.get(0))
            .unwrap();
        let snapshots: i64 = db
            .query_row("SELECT count(*) FROM snapshots", [], |row| row.get(0))
            .unwrap();
        assert_eq!((telemetry, snapshots), (1, 1));
    }

    #[test]
    fn 自动备份每日一份并只轮转自动备份文件() {
        let temp = tempfile::tempdir().unwrap();
        let db = crate::db::open(&temp.path().join("server.db")).unwrap();
        db.execute(
            "INSERT INTO clients(client_id,hostname,first_seen,last_seen) VALUES('c1','pc','now','now')",
            [],
        )
        .unwrap();
        let policy = MaintenancePolicy {
            telemetry_retention_days: 0,
            snapshot_retention_days: 0,
            nms_metrics_retention_days: 0,
            backup_keep: 2,
            backup_dir: None,
        };
        let dir = temp.path().join("backups");
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "furnace-server-auto-20261220-010000.db",
            "furnace-server-auto-20261221-010000.db",
            "furnace-server-auto-20261222-010000.db",
            "manual-backup.db",
        ] {
            std::fs::write(dir.join(name), b"old").unwrap();
        }
        let now = at("2026-12-24T03:10:00Z");
        let report = run_daily(&db, &policy, now).unwrap();
        let backup = report.backup_file.expect("应生成当日自动备份");
        assert_eq!(report.backups_removed, 2);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert!(left.contains(&"manual-backup.db".to_string()));
        assert_eq!(
            left.iter()
                .filter(|name| name.starts_with(AUTO_BACKUP_PREFIX))
                .count(),
            2
        );
        // 同一天再次运行不重复备份。
        let second = run_daily(&db, &policy, now).unwrap();
        assert!(second.backup_skipped);
        assert!(second.backup_file.is_none());
        assert_eq!(second.backups_removed, 0);
        // 备份文件应是可读的 SQLite 数据库。
        let connection = Connection::open(backup).unwrap();
        let count: i64 = connection
            .query_row("SELECT count(*) FROM clients", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn 清理过期_nms_指标采样() {
        let temp = tempfile::tempdir().unwrap();
        let db = crate::db::open(&temp.path().join("test.db")).unwrap();
        db.execute(
            "INSERT INTO nms_devices(id,name,mgmt_ip,created_at,updated_at) VALUES(1,'sw','10.0.0.1','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO nms_interface_samples(device_id,if_index,sampled_at,in_bps,out_bps,oper_status)
             VALUES(1,1,'2026-01-01T00:00:00Z',1,1,1),(1,1,'2026-12-20T00:00:00Z',1,1,1)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO nms_device_samples(device_id,sampled_at,cpu_percent) VALUES(1,'2026-01-01T00:00:00Z',1),(1,'2026-12-20T00:00:00Z',2)",
            [],
        )
        .unwrap();
        let policy = MaintenancePolicy {
            telemetry_retention_days: 0,
            snapshot_retention_days: 0,
            nms_metrics_retention_days: 30,
            backup_keep: 0,
            backup_dir: None,
        };
        let report = run_daily(&db, &policy, at("2026-12-24T00:00:00Z")).unwrap();
        assert_eq!(report.nms_metrics_deleted, 2);
        let remaining_if: i64 = db
            .query_row("SELECT count(*) FROM nms_interface_samples", [], |r| {
                r.get(0)
            })
            .unwrap();
        let remaining_dev: i64 = db
            .query_row("SELECT count(*) FROM nms_device_samples", [], |r| r.get(0))
            .unwrap();
        assert_eq!((remaining_if, remaining_dev), (1, 1));
    }
}
