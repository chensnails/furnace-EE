//! Periodic server observation; time without a monitor tick remains unknown.
use crate::api::AppState;
use rusqlite::params;
use std::{net::Ipv4Addr, time::Duration};

pub fn start(state: AppState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let state = state.clone();
            let _ = tokio::task::spawn_blocking(move || observe(&state)).await;
        }
    });
}

fn observe(state: &AppState) {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let cutoff = (chrono::Utc::now() - chrono::Duration::hours(24))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let targets = {
        let Ok(db) = state.database.lock() else {
            return;
        };
        if db
            .execute(
                "INSERT OR IGNORE INTO statistics_monitor_ticks(observed_at) VALUES(?1)",
                params![now],
            )
            .is_err()
        {
            return;
        }
        let Ok(mut stmt) = db.prepare("SELECT c.client_id,c.ip_addresses FROM clients c JOIN telemetry_latest t ON t.client_id=c.client_id WHERE c.deleted_at IS NULL AND t.received_at>=?1 AND c.client_kind='probe' LIMIT 512") else { return };
        let Ok(rows) = stmt.query_map(params![cutoff], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) else {
            return;
        };
        rows.filter_map(Result::ok)
            .filter_map(|(id, text)| {
                let addresses: Vec<String> = serde_json::from_str(&text).ok()?;
                let address = addresses
                    .into_iter()
                    .filter_map(|v| v.parse::<Ipv4Addr>().ok())
                    .find(|ip| ip.is_private() && !ip.is_loopback() && !ip.is_link_local())?;
                Some((id, address))
            })
            .collect::<Vec<_>>()
    };
    for group in targets.chunks(16) {
        let results = std::thread::scope(|scope| {
            let handles = group
                .iter()
                .map(|(id, address)| {
                    scope.spawn(move || {
                        #[cfg(windows)]
                        let result = std::process::Command::new("ping")
                            .args(["-n", "1", "-w", "1000", &address.to_string()])
                            .output();
                        #[cfg(not(windows))]
                        let result = std::process::Command::new("ping")
                            .args(["-n", "-c", "1", "-W", "1", &address.to_string()])
                            .output();
                        let status = result.ok()?.status.code()?;
                        let success = match status {
                            0 => true,
                            1 => false,
                            _ => return None,
                        };
                        Some((id.clone(), *address, success))
                    })
                })
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .filter_map(|h| h.join().ok().flatten())
                .collect::<Vec<_>>()
        });
        if let Ok(db) = state.database.lock() {
            for (id, address, success) in results {
                let _=db.execute("INSERT INTO statistics_ping(client_id,observed_at,address,success,latency_ms) VALUES(?1,?2,?3,?4,NULL)",params![id,chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis,true),address.to_string(),success]);
            }
        }
    }
}
