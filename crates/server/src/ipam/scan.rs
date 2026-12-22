//! IPAM 探测引擎：ICMP / TCP 存活判定与 MAC 采集，支持异步扫描任务与并发上限。

use super::{AppState, sort_key};
use crate::error::ApiError;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 单次扫描的最长执行时间；超时后的地址记为 skipped。
const SCAN_DEADLINE: Duration = Duration::from_secs(150);
/// 同时探测的主机数量。
const SCAN_CONCURRENCY: usize = 32;
const TCP_PROBE_PORTS: [u16; 6] = [22, 80, 443, 445, 3389, 8080];

pub async fn start_scan_task(
    state: &AppState,
    network_id: i64,
    max_hosts: usize,
) -> Result<i64, ApiError> {
    let max_hosts = max_hosts.clamp(1, super::MAX_SCAN_HOSTS as usize);
    let task_id = state
        .with_database(move |db| {
            let cidr: Option<String> = db
                .query_row(
                    "SELECT cidr FROM ipam_networks WHERE id=?1",
                    params![network_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(cidr) = cidr else {
                return Err(ApiError::not_found("网段"));
            };
            db.execute(
                "INSERT INTO ipam_scan_tasks(network_id,cidr,status,total,created_at)
                 VALUES(?1,?2,'queued',0,?3)",
                params![network_id, cidr, super::now_rfc3339()],
            )?;
            Ok::<i64, ApiError>(db.last_insert_rowid())
        })
        .await?;
    let state = state.clone();
    tokio::spawn(async move {
        run_scan_task(state, task_id, network_id, max_hosts).await;
    });
    Ok(task_id)
}

async fn run_scan_task(state: AppState, task_id: i64, network_id: i64, max_hosts: usize) {
    let addresses: Result<Vec<(i64, String, String)>, ApiError> = state
        .with_database(move |db| {
            let mut statement = db.prepare(
                "SELECT id, address, status FROM ipam_addresses WHERE network_id=?1 ORDER BY id",
            )?;
            let rows = statement
                .query_map(params![network_id], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<_, ApiError>(rows)
        })
        .await;
    let mut rows = match addresses {
        Ok(rows) => rows,
        Err(error) => {
            fail_task(&state, task_id, &error.message).await;
            return;
        }
    };
    if rows.is_empty() {
        let network: Result<Option<String>, ApiError> = state
            .with_database(move |db| {
                Ok::<_, ApiError>(
                    db.query_row(
                        "SELECT cidr FROM ipam_networks WHERE id=?1",
                        params![network_id],
                        |row| row.get(0),
                    )
                    .optional()?,
                )
            })
            .await;
        match network {
            Ok(Some(_)) => {}
            Ok(None) => {
                fail_task(&state, task_id, "网段不存在").await;
                return;
            }
            Err(error) => {
                fail_task(&state, task_id, &error.message).await;
                return;
            }
        }
    }
    rows.sort_by_key(|row| sort_key(&row.1));
    let total_available = rows.len();
    let truncated = total_available > max_hosts;
    rows.truncate(max_hosts);
    let total = rows.len();
    let update_total = state
        .with_database(move |db| {
            db.execute(
                "UPDATE ipam_scan_tasks SET total=?1, truncated=?2 WHERE id=?3",
                params![total as i64, i64::from(truncated), task_id],
            )?;
            Ok::<_, ApiError>(())
        })
        .await;
    if let Err(error) = update_total {
        fail_task(&state, task_id, &error.message).await;
        return;
    }

    let deadline = Instant::now() + SCAN_DEADLINE;
    let mut outcomes: Vec<Option<(bool, String, String)>> = vec![None; rows.len()];
    let mut scanned = 0_usize;
    for (chunk_index, chunk) in rows.chunks(SCAN_CONCURRENCY).enumerate() {
        let mut set = tokio::task::JoinSet::new();
        for (offset, row) in chunk.iter().enumerate() {
            let index = chunk_index * SCAN_CONCURRENCY + offset;
            let address = row.1.clone();
            set.spawn_blocking(move || (index, probe_address(&address, deadline)));
        }
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok((index, result)) => {
                    outcomes[index] = Some(result);
                    scanned += 1;
                }
                Err(error) => {
                    eprintln!("IPAM 探测任务异常：{error}");
                    scanned += 1;
                }
            }
        }
        let progress = scanned;
        let _ = state
            .with_database(move |db| {
                db.execute(
                    "UPDATE ipam_scan_tasks SET scanned=?1 WHERE id=?2",
                    params![progress as i64, task_id],
                )?;
                Ok::<_, ApiError>(())
            })
            .await;
    }

    let mut online_count = 0_i64;
    let mut idle_count = 0_i64;
    let mut skipped_count = 0_i64;
    let now = super::now_rfc3339();
    let payload: Vec<Value> = rows
        .iter()
        .zip(outcomes)
        .filter_map(|(row, outcome)| {
            let (online, mac, method) = outcome.unwrap_or((false, String::new(), "error".into()));
            if method == "skipped" {
                skipped_count += 1;
                return None;
            }
            if online {
                online_count += 1;
            } else {
                idle_count += 1;
            }
            Some(json!({
                "id": row.0,
                "address": row.1,
                "previous_status": row.2,
                "online": online,
                "mac": mac,
                "method": method,
            }))
        })
        .collect();

    let save_result: Result<(), ApiError> = state
        .with_database(move |db| {
            let transaction = db.unchecked_transaction()?;
            for item in &payload {
                let id = item["id"].as_i64().unwrap_or_default();
                let previous = item["previous_status"].as_str().unwrap_or("available");
                let online = item["online"].as_bool().unwrap_or(false);
                let mac = item["mac"].as_str().unwrap_or_default();
                let method = item["method"].as_str().unwrap_or_default();
                let status = if online && previous == "available" {
                    "allocated"
                } else {
                    previous
                };
                transaction.execute(
                    "UPDATE ipam_addresses SET status=?1,
                        mac=CASE WHEN ?2<>'' THEN ?2 ELSE mac END,
                        probe_method=CASE WHEN ?3<>'' THEN ?3 ELSE probe_method END,
                        updated_at=?4
                     WHERE id=?5",
                    params![status, mac, method, now, id],
                )?;
            }
            let results_json = serde_json::to_string(
                &payload
                    .iter()
                    .map(|item| {
                        json!({
                            "address": item["address"],
                            "online": item["online"],
                            "mac": item["mac"],
                            "method": item["method"],
                        })
                    })
                    .collect::<Vec<_>>(),
            )
            .unwrap_or_else(|_| "[]".into());
            transaction.execute(
                "UPDATE ipam_scan_tasks SET status='done', scanned=?1, online=?2, idle=?3,
                    skipped=?4, truncated=?5, results_json=?6, finished_at=?7 WHERE id=?8",
                params![
                    online_count + idle_count + skipped_count,
                    online_count,
                    idle_count,
                    skipped_count,
                    i64::from(truncated),
                    results_json,
                    super::now_rfc3339(),
                    task_id
                ],
            )?;
            transaction.commit()?;
            if let Err(error) = crate::linkage::reconcile(db) {
                eprintln!("IP 扫描后联动对账失败：{}", error.message);
            }
            Ok::<(), ApiError>(())
        })
        .await;
    if let Err(error) = save_result {
        fail_task(&state, task_id, &error.message).await;
    }
}

async fn fail_task(state: &AppState, task_id: i64, message: &str) {
    let message = message.to_string();
    let _ = state
        .with_database(move |db| {
            db.execute(
                "UPDATE ipam_scan_tasks SET status='failed', error=?1, finished_at=?2 WHERE id=?3",
                params![message, super::now_rfc3339(), task_id],
            )?;
            Ok::<_, ApiError>(())
        })
        .await;
}

/// 探测单个地址：先 ping，再尝试常见 TCP 端口；MAC 来自 arping / 邻居表，均为尽力而为。
pub fn probe_address(address: &str, deadline: Instant) -> (bool, String, String) {
    if Instant::now() >= deadline {
        return (false, String::new(), "skipped".into());
    }
    let mut mac = String::new();
    let mut method = String::new();
    let mut online = false;
    #[cfg(unix)]
    {
        if let Ok(output) = Command::new("arping")
            .args(["-c", "1", "-w", "1", address])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(found) = find_mac(&text) {
                mac = found;
                method = "arp".into();
                // 二层 ARP 有应答即可判定在线（部分主机禁用 ICMP）。
                online = true;
            }
        }
    }
    if !online {
        online = ping(address);
        if online {
            method = "icmp".into();
        }
    }
    if !online {
        for port in TCP_PROBE_PORTS {
            if Instant::now() >= deadline {
                break;
            }
            if tcp_open(address, port) {
                online = true;
                method = format!("tcp:{port}");
                break;
            }
        }
    }
    if mac.is_empty()
        && cfg!(target_os = "linux")
        && let Ok(output) = Command::new("ip")
            .args(["neigh", "show", address])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
    {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(found) = find_mac(&text) {
            mac = found;
            if method.is_empty() {
                method = "neighbor".into();
            }
        }
    }
    (online, mac, method)
}

fn ping(address: &str) -> bool {
    let mut command = Command::new("ping");
    #[cfg(windows)]
    command.args(["-n", "1", "-w", "800", address]);
    #[cfg(not(windows))]
    command.args(["-c", "1", "-W", "1", address]);
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn tcp_open(address: &str, port: u16) -> bool {
    let Ok(targets) = (address, port).to_socket_addrs() else {
        return false;
    };
    let timeout = Duration::from_millis(350);
    for target in targets.take(2) {
        let target: SocketAddr = target;
        if TcpStream::connect_timeout(&target, timeout).is_ok() {
            return true;
        }
    }
    false
}

/// 从命令输出中提取 `xx:xx:xx:xx:xx:xx` 形态的 MAC 地址。
pub fn find_mac(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.len() < 17 {
        return None;
    }
    for start in 0..=(bytes.len() - 17) {
        let window = &bytes[start..start + 17];
        let valid = window.iter().enumerate().all(|(index, byte)| {
            if index % 3 == 2 {
                *byte == b':' || *byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        });
        if !valid {
            continue;
        }
        let boundary_before = start == 0 || !bytes[start - 1].is_ascii_hexdigit();
        let boundary_after = start + 17 >= bytes.len() || !bytes[start + 17].is_ascii_hexdigit();
        if !boundary_before || !boundary_after {
            continue;
        }
        let mut mac = String::with_capacity(17);
        for (index, byte) in window.iter().enumerate() {
            if index % 3 == 2 {
                mac.push(':');
            } else {
                mac.push((*byte as char).to_ascii_lowercase());
            }
        }
        return Some(mac);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 提取_mac_地址() {
        let sample = "Unicast reply from 10.100.20.1 [00:1A:2B:3C:4D:5E] 0.5ms";
        assert_eq!(find_mac(sample).as_deref(), Some("00:1a:2b:3c:4d:5e"));
        assert_eq!(
            find_mac("10.100.20.1 dev eth0 lladdr aa-bb-cc-dd-ee-ff REACHABLE").as_deref(),
            Some("aa:bb:cc:dd:ee:ff")
        );
        assert_eq!(find_mac("no address here"), None);
        assert_eq!(find_mac("x0011223344556677889900aabbccddeeff00"), None);
    }

    #[test]
    fn 超过截止时间返回_skipped() {
        let (online, mac, method) = probe_address("127.0.0.1", Instant::now());
        assert!(!online);
        assert!(mac.is_empty());
        assert_eq!(method, "skipped");
    }
}
