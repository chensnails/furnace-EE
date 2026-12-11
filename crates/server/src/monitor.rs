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
                }
            })
            .await;
        }
    });
}
