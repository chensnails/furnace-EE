//! Record periods when the server is available for uptime calculations.
use crate::api::AppState;
use rusqlite::params;
use std::time::Duration;

pub fn start(state: AppState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let state = state.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(db) = state.database.lock() {
                    let now =
                        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
                    let _ = db.execute(
                        "INSERT OR IGNORE INTO statistics_monitor_ticks(observed_at) VALUES(?1)",
                        params![now],
                    );
                    let _ = record_transitions(&db, &now);
                    if let Err(error) = evaluate_offline_alerts(&db, &now) {
                        eprintln!("offline alert evaluation failed: {error}");
                    }
                    if let Err(error) = evaluate_ping_alerts(&db, &now) {
                        eprintln!("ping alert evaluation failed: {error}");
                    }
                    if let Err(error) = evaluate_disk_alerts(&db, &now) {
                        eprintln!("disk alert evaluation failed: {error}");
                    }
                }
            })
            .await;
        }
    });
}

fn evaluate_ping_alerts(db: &rusqlite::Connection, now: &str) -> rusqlite::Result<()> {
    let rules: Option<String> = db
        .query_row("SELECT value FROM meta WHERE key='alert_rules'", [], |r| {
            r.get(0)
        })
        .ok();
    let failures = rules
        .as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| v.get("ping_failures").and_then(|n| n.as_u64()))
        .filter(|n| (1..=100).contains(n))
        .unwrap_or(3) as i64;
    let mut stmt = db.prepare("SELECT c.client_id, p.target, p.success, p.observed_at FROM agnet_connectivity p LEFT JOIN client_aliases a ON a.alias=p.origin_client_id JOIN clients c ON c.client_id=COALESCE(a.client_id,p.origin_client_id) WHERE c.deleted_at IS NULL AND c.client_kind='probe' ORDER BY c.client_id,p.target,p.observed_at DESC")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut groups = std::collections::HashMap::<(String, String), Vec<(bool, String)>>::new();
    for (id, target, success, observed) in rows {
        let group = groups.entry((id, target)).or_default();
        if group.len() < failures as usize {
            group.push((success, observed));
        }
    }
    for ((id, target), observations) in groups {
        if !matches!(target.as_str(), "server" | "gateway" | "internet") {
            continue;
        }
        // Missing or stale data is unknown; it must not raise or clear an alert.
        let fresh: bool = db.query_row(
            "SELECT ?1 >= strftime('%Y-%m-%dT%H:%M:%fZ','now','-2 minutes')",
            params![observations[0].1],
            |r| r.get(0),
        )?;
        if !fresh {
            continue;
        }
        let active = if observations[0].0 {
            false
        } else if observations.len() == failures as usize && observations.iter().all(|o| !o.0) {
            true
        } else {
            continue;
        };
        let kind = format!("ping_{target}");
        set_alert(db, &id, &kind, active, now)?;
    }
    Ok(())
}

fn evaluate_disk_alerts(db: &rusqlite::Connection, now: &str) -> rusqlite::Result<()> {
    let rules: Option<String> = db
        .query_row(
            "SELECT value FROM meta WHERE key='alert_rules'",
            [],
            |row| row.get(0),
        )
        .ok();
    let threshold = rules
        .as_deref()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .and_then(|v| v.get("disk_free_percent").and_then(|v| v.as_u64()))
        .filter(|v| (1..=99).contains(v))
        .unwrap_or(10);
    let mut statement = db.prepare("SELECT t.client_id,t.payload_json FROM telemetry_latest t JOIN clients c ON c.client_id=t.client_id WHERE c.deleted_at IS NULL AND c.client_kind='probe' AND t.received_at >= strftime('%Y-%m-%dT%H:%M:%fZ','now','-2 minutes')")?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, json) in rows {
        let Ok(payload) = serde_json::from_str::<furnace_protocol::TelemetryPayload>(&json) else {
            continue;
        };
        let disks: Vec<_> = payload
            .disks
            .iter()
            .filter(|disk| disk.total_bytes > 0 && disk.free_bytes <= disk.total_bytes)
            .collect();
        if disks.is_empty() {
            continue;
        }
        let active = disks.iter().any(|disk| {
            (disk.free_bytes as f64 * 100.0 / disk.total_bytes as f64) < threshold as f64
        });
        set_alert(db, &id, "disk_low", active, now)?;
    }
    Ok(())
}

fn evaluate_offline_alerts(db: &rusqlite::Connection, now: &str) -> rusqlite::Result<()> {
    let rules: Option<String> = db
        .query_row(
            "SELECT value FROM meta WHERE key='alert_rules'",
            [],
            |row| row.get(0),
        )
        .ok();
    let minutes = rules
        .as_deref()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .and_then(|v| v.get("offline_minutes").and_then(|v| v.as_u64()))
        .filter(|v| (2..=10080).contains(v))
        .unwrap_or(5);
    let modifier = format!("-{minutes} minutes");
    let mut statement = db.prepare("SELECT c.client_id, t.received_at < strftime('%Y-%m-%dT%H:%M:%fZ','now',?1) FROM clients c JOIN telemetry_latest t ON t.client_id=c.client_id WHERE c.deleted_at IS NULL AND c.client_kind='probe'")?;
    let rows = statement
        .query_map(params![modifier], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, active) in rows {
        set_alert(db, &id, "offline", active, now)?;
    }
    Ok(())
}

fn set_alert(
    db: &rusqlite::Connection,
    id: &str,
    kind: &str,
    active: bool,
    now: &str,
) -> rusqlite::Result<()> {
    let previous: Option<bool> = db
        .query_row(
            "SELECT active FROM device_alerts WHERE client_id=?1 AND kind=?2",
            params![id, kind],
            |r| r.get(0),
        )
        .ok();
    let tx = db.unchecked_transaction()?;
    tx.execute("INSERT INTO device_alerts(client_id,kind,active,updated_at) VALUES(?1,?2,?3,?4) ON CONFLICT(client_id,kind) DO UPDATE SET active=excluded.active,updated_at=CASE WHEN active != excluded.active THEN excluded.updated_at ELSE updated_at END", params![id,kind,active,now])?;
    if (previous.is_some_and(|old| old != active)) || (previous.is_none() && active) {
        let event = if active {
            format!("alert_{kind}")
        } else {
            format!("alert_{kind}_cleared")
        };
        if active {
            tx.execute(
                "INSERT INTO alert_occurrences(client_id,kind,started_at) VALUES(?1,?2,?3)",
                params![id, kind, now],
            )?;
        } else {
            tx.execute("UPDATE alert_occurrences SET recovered_at=?3 WHERE client_id=?1 AND kind=?2 AND recovered_at IS NULL", params![id,kind,now])?;
        }
        tx.execute(
            "INSERT INTO device_events(client_id,kind,occurred_at) VALUES(?1,?2,?3)",
            params![id, event, now],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn record_transitions(db: &rusqlite::Connection, now: &str) -> rusqlite::Result<()> {
    // Only emit transitions for devices with an existing observed state.
    let transaction = db.unchecked_transaction()?;
    transaction.execute("INSERT INTO device_events(client_id,kind,occurred_at)
        SELECT c.client_id, CASE WHEN t.received_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-2 minutes') THEN 'online' ELSE 'offline' END, ?1
        FROM clients c JOIN telemetry_latest t ON t.client_id=c.client_id
        JOIN device_monitor_state s ON s.client_id=c.client_id
        WHERE c.deleted_at IS NULL AND c.client_kind='probe'
        AND s.online != (t.received_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-2 minutes'))", params![now])?;
    transaction.execute("INSERT INTO device_monitor_state(client_id,online)
            SELECT c.client_id, (t.received_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-2 minutes'))
            FROM clients c JOIN telemetry_latest t ON t.client_id=c.client_id
            WHERE c.deleted_at IS NULL AND c.client_kind='probe'
            ON CONFLICT(client_id) DO UPDATE SET online=excluded.online", [])?;
    transaction.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_offline_and_recovery_once() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("monitor.db")).unwrap();
        db.execute("INSERT INTO clients(client_id,first_seen,last_seen,client_kind) VALUES('probe-test','2026-01-01','2026-01-01','probe')", []).unwrap();
        db.execute("INSERT INTO telemetry_latest(client_id,received_at,payload_json) VALUES('probe-test',strftime('%Y-%m-%dT%H:%M:%fZ','now'),'{}')", []).unwrap();
        record_transitions(&db, "2026-01-01T00:00:00.000Z").unwrap();
        db.execute(
            "UPDATE telemetry_latest SET received_at='2020-01-01T00:00:00.000Z'",
            [],
        )
        .unwrap();
        record_transitions(&db, "2026-01-01T00:01:00.000Z").unwrap();
        record_transitions(&db, "2026-01-01T00:02:00.000Z").unwrap();
        db.execute(
            "UPDATE telemetry_latest SET received_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')",
            [],
        )
        .unwrap();
        record_transitions(&db, "2026-01-01T00:03:00.000Z").unwrap();
        let mut statement = db
            .prepare("SELECT kind FROM device_events ORDER BY id")
            .unwrap();
        let events: Vec<String> = statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(events, ["offline", "online"]);
    }

    #[test]
    fn offline_alert_clears_after_telemetry_returns() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("alerts.db")).unwrap();
        db.execute("INSERT INTO clients(client_id,first_seen,last_seen,client_kind) VALUES('probe','2020','2020','probe')", []).unwrap();
        db.execute("INSERT INTO telemetry_latest(client_id,received_at,payload_json) VALUES('probe','2020-01-01T00:00:00.000Z','{}')", []).unwrap();
        evaluate_offline_alerts(&db, "2026-01-01T00:00:00.000Z").unwrap();
        let active: bool = db
            .query_row(
                "SELECT active FROM device_alerts WHERE client_id='probe' AND kind='offline'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(active);
        db.execute(
            "UPDATE telemetry_latest SET received_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')",
            [],
        )
        .unwrap();
        evaluate_offline_alerts(&db, "2026-01-01T00:01:00.000Z").unwrap();
        let active: bool = db
            .query_row(
                "SELECT active FROM device_alerts WHERE client_id='probe' AND kind='offline'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!active);
    }

    #[test]
    fn disk_alert_changes_only_with_valid_recent_disk_data() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("disk.db")).unwrap();
        db.execute("INSERT INTO clients(client_id,first_seen,last_seen,client_kind) VALUES('probe','2020','2020','probe')", []).unwrap();
        let mut payload = furnace_protocol::TelemetryPayload::default();
        payload.disks.push(furnace_protocol::DiskTelemetry {
            mount: "C:".into(),
            total_bytes: 100,
            free_bytes: 5,
            usage_percent: 95.0,
        });
        db.execute("INSERT INTO telemetry_latest(client_id,received_at,payload_json) VALUES('probe',strftime('%Y-%m-%dT%H:%M:%fZ','now'),?1)", params![serde_json::to_string(&payload).unwrap()]).unwrap();
        evaluate_disk_alerts(&db, "2026-01-01T00:00:00.000Z").unwrap();
        let active = || {
            db.query_row(
                "SELECT active FROM device_alerts WHERE client_id='probe' AND kind='disk_low'",
                [],
                |r| r.get::<_, bool>(0),
            )
            .unwrap()
        };
        assert!(active());
        payload.disks.clear();
        db.execute(
            "UPDATE telemetry_latest SET payload_json=?1",
            params![serde_json::to_string(&payload).unwrap()],
        )
        .unwrap();
        evaluate_disk_alerts(&db, "2026-01-01T00:01:00.000Z").unwrap();
        assert!(active());
        payload.disks.push(furnace_protocol::DiskTelemetry {
            mount: "C:".into(),
            total_bytes: 100,
            free_bytes: 50,
            usage_percent: 50.0,
        });
        db.execute(
            "UPDATE telemetry_latest SET payload_json=?1",
            params![serde_json::to_string(&payload).unwrap()],
        )
        .unwrap();
        evaluate_disk_alerts(&db, "2026-01-01T00:02:00.000Z").unwrap();
        assert!(!active());
    }

    #[test]
    fn ping_alert_requires_consecutive_failures_and_records_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("ping-alert.db")).unwrap();
        db.execute("INSERT INTO clients(client_id,first_seen,last_seen,client_kind) VALUES('probe','2020','2020','probe')", []).unwrap();
        db.execute("INSERT INTO meta(key,value) VALUES('alert_rules','{\"offline_minutes\":5,\"disk_free_percent\":10,\"ping_failures\":3}')", []).unwrap();
        // The primary key includes observed_at, so use distinct recent timestamps.
        for second in 0..3 {
            db.execute("INSERT INTO agnet_connectivity(origin_client_id,observed_at,target,address,success) VALUES('probe',strftime('%Y-%m-%dT%H:%M:%fZ','now',?1),'server','127.0.0.1',0)", params![format!("-{second} seconds")]).unwrap();
        }
        evaluate_ping_alerts(&db, "2026-01-01T00:00:00.000Z").unwrap();
        assert!(
            db.query_row(
                "SELECT active FROM device_alerts WHERE client_id='probe' AND kind='ping_server'",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
        );
        db.execute("INSERT OR REPLACE INTO agnet_connectivity(origin_client_id,observed_at,target,address,success) VALUES('probe',strftime('%Y-%m-%dT%H:%M:%fZ','now','+1 seconds'),'server','127.0.0.1',1)", []).unwrap();
        evaluate_ping_alerts(&db, "2026-01-01T00:01:00.000Z").unwrap();
        assert!(
            !db.query_row(
                "SELECT active FROM device_alerts WHERE client_id='probe' AND kind='ping_server'",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap()
        );
        let events: i64 = db.query_row("SELECT count(*) FROM device_events WHERE kind IN ('alert_ping_server','alert_ping_server_cleared')", [], |r| r.get(0)).unwrap();
        assert_eq!(events, 2);
    }
}
