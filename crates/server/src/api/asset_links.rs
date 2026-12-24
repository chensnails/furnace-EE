//! 部件资产关联：只读取完整成功批次，所有候选由管理员确认。
use super::{ApiError, AppState, canonical_asset_serial, serial_similarity};
use axum::{Json, extract::State};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Clone, Serialize)]
struct Asset {
    epandian_id: String,
    asset_code: Option<String>,
    user_name: Option<String>,
    serial_no: Option<String>,
    asset_name: Option<String>,
    category: Option<String>,
}

#[derive(Deserialize)]
pub struct LinkRequest {
    client_id: String,
    part_kind: String,
    serial: String,
    asset_id: String,
    generation: i64,
}

#[derive(Deserialize)]
pub struct UnlinkRequest {
    client_id: String,
    part_kind: String,
    serial: String,
}

/// 读取最近成功同步批次中的有效资产（原资产系统的 `presence=present` 视图）。
/// 批次号取最近一次成功同步的运行编号；无成功批次时提示先同步。
async fn inventory(state: &AppState) -> Result<(i64, Vec<Asset>), ApiError> {
    state
        .with_database(|db| {
            let generation: Option<i64> = db.query_row(
                "SELECT MAX(id) FROM it_asset_sync_runs WHERE status='success'",
                [],
                |row| row.get(0),
            )?;
            let generation = generation.ok_or_else(|| {
                ApiError::bad_request("资产系统尚无成功同步批次，请先在资产系统同步")
            })?;
            let mut statement = db.prepare(
                "SELECT epandian_id, asset_code, user_name, serial_no, asset_name, category
                 FROM it_assets WHERE sync_presence='present'
                 ORDER BY asset_name, epandian_id",
            )?;
            let assets = statement
                .query_map([], |row| {
                    Ok(Asset {
                        epandian_id: row.get(0)?,
                        asset_code: row.get(1)?,
                        user_name: row.get(2)?,
                        serial_no: row.get(3)?,
                        asset_name: row.get(4)?,
                        category: row.get(5)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut ids = HashSet::new();
            if assets
                .iter()
                .any(|item| !ids.insert(item.epandian_id.as_str()))
            {
                return Err(ApiError::internal("资产批次存在重复记录"));
            }
            Ok((generation, assets))
        })
        .await
}

fn parts(db: &rusqlite::Connection) -> Result<Vec<(String, String, String, String)>, ApiError> {
    let mut stmt = db.prepare("SELECT c.client_id,COALESCE(NULLIF(c.note,''),c.hostname,c.client_id),s.payload_json FROM clients c JOIN snapshots s ON s.id=(SELECT id FROM snapshots WHERE client_id=c.client_id ORDER BY id DESC LIMIT 1) WHERE c.deleted_at IS NULL")?;
    let records = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = Vec::new();
    for (id, name, payload) in records {
        let Ok(value) = serde_json::from_str::<Value>(&payload) else {
            continue;
        };
        for (kind, path) in [
            ("computer", "/serials/computer/serial"),
            ("display", "/serials/displays"),
        ] {
            let values: Vec<&str> = if kind == "display" {
                value
                    .pointer(path)
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.get("serial").and_then(Value::as_str))
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                value
                    .pointer(path)
                    .and_then(Value::as_str)
                    .into_iter()
                    .collect()
            };
            for serial in values {
                let serial = serial.trim();
                let normalized = canonical_asset_serial(serial);
                if normalized.len() >= 8
                    && !matches!(
                        normalized.as_str(),
                        "DEFAULTSTRING"
                            | "TOBEFILLEDBYOEM"
                            | "SYSTEMSERIALNUMBER"
                            | "NOTSPECIFIED"
                            | "UNKNOWN"
                            | "00000000"
                            | "FFFFFFFF"
                    )
                {
                    result.push((
                        id.clone(),
                        name.clone(),
                        kind.to_string(),
                        serial.to_string(),
                    ));
                }
            }
        }
    }
    Ok(result)
}

async fn preview(state: &AppState) -> Result<(i64, Vec<Value>), ApiError> {
    let (generation, assets) = inventory(state).await?;
    let records = state.with_database(|db| {
        let parts = parts(db)?;
        let mut rows = Vec::new();
        for (client_id, name, kind, serial) in parts {
            let mut stmt = db.prepare("SELECT serial,asset_id,asset_code,user_name,asset_serial,confirmed_at FROM component_asset_links WHERE client_id=?1 AND part_kind=?2")?;
            let links = stmt.query_map(params![client_id,kind], |row| Ok((row.get::<_,String>(0)?,json!({"asset_id":row.get::<_,String>(1)?,"asset_code":row.get::<_,Option<String>>(2)?,"user_name":row.get::<_,Option<String>>(3)?,"asset_serial":row.get::<_,Option<String>>(4)?,"confirmed_at":row.get::<_,String>(5)?}))))?.collect::<Result<Vec<_>,_>>()?;
            let link = links.into_iter().find(|(stored,_)| canonical_asset_serial(stored) == canonical_asset_serial(&serial)).map(|(_,value)| value);
            rows.push((client_id,name,kind,serial,link));
        }
        Ok(rows)
    }).await?;
    let result = tokio::task::spawn_blocking(move || {
    let mut result = Vec::new();
    let mut counts = std::collections::HashMap::new();
    let mut display_devices: std::collections::HashMap<String, std::collections::HashSet<String>> = std::collections::HashMap::new();
    let mut emitted: std::collections::HashSet<(String, String, String)> = std::collections::HashSet::new();
    let mut index: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
    for (i, asset) in assets.iter().enumerate() {
        let serial = canonical_asset_serial(asset.serial_no.as_deref().unwrap_or_default());
        if (8..=128).contains(&serial.len()) {
            index.entry(format!("p{}", &serial[..3])).or_default().push(i);
            index.entry(format!("s{}", &serial[serial.len()-3..])).or_default().push(i);
        }
    }
    for (client_id, _, kind, serial, _) in &records {
        *counts.entry((client_id.clone(),kind.clone(),canonical_asset_serial(serial))).or_insert(0usize) += 1;
        if kind == "display" { display_devices.entry(canonical_asset_serial(serial)).or_default().insert(client_id.clone()); }
    }
    for (client_id, name, kind, serial, link) in records {
        let duplicate = counts.get(&(client_id.clone(),kind.clone(),canonical_asset_serial(&serial))).copied().unwrap_or(0) > 1;
        let shared_serial = kind == "display" && display_devices.get(&canonical_asset_serial(&serial)).is_some_and(|devices| devices.len() > 1);
        if !emitted.insert((client_id.clone(),kind.clone(),canonical_asset_serial(&serial))) { continue; }
        let local_normalized = canonical_asset_serial(&serial);
        let mut indices = index.get(&format!("p{}", &local_normalized[..3])).cloned().unwrap_or_default();
        indices.extend(index.get(&format!("s{}", &local_normalized[local_normalized.len()-3..])).into_iter().flatten().copied());
        indices.sort_unstable(); indices.dedup();
        let mut candidates: Vec<Value> = indices.into_iter().filter_map(|index| {
            let asset = &assets[index];
            let remote = asset.serial_no.as_deref()?;
            let remote_normalized = canonical_asset_serial(remote);
            let longest = local_normalized.len().max(remote_normalized.len());
            if remote_normalized.len() < 8 || longest > 128 || local_normalized.len().abs_diff(remote_normalized.len()) * 100 > longest * 15 { return None; }
            if local_normalized != remote_normalized && !local_normalized.starts_with(&remote_normalized[..3]) && !local_normalized.ends_with(&remote_normalized[remote_normalized.len()-3..]) { return None; }
            let score = serial_similarity(&serial, remote);
            (score >= 85).then(|| json!({"asset":asset,"score":score}))
        }).collect();
        candidates.sort_by_key(|item| std::cmp::Reverse(item["score"].as_i64().unwrap_or_default()));
        candidates.truncate(10);
        let link_current = link.as_ref().and_then(|v| v["asset_id"].as_str()).and_then(|id| assets.iter().find(|asset| asset.epandian_id == id));
        let serial_changed = link.as_ref().zip(link_current).is_some_and(|(stored,current)| canonical_asset_serial(stored["asset_serial"].as_str().unwrap_or_default()) != canonical_asset_serial(current.serial_no.as_deref().unwrap_or_default()));
        result.push(json!({"client_id":client_id,"device_name":name,"part_kind":kind,"serial":serial,"duplicate":duplicate,"shared_serial":shared_serial,"link":link,"link_current":link_current,"serial_changed":serial_changed,"candidates":candidates}));
    }
    result
    }).await.map_err(|_| ApiError::internal("资产匹配任务失败"))?;
    Ok((generation, result))
}

pub async fn list(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let (generation, items) = preview(&state).await?;
    Ok(Json(
        json!({"generation":generation,"items":items,"asset_url":Value::Null}),
    ))
}

/// 资产同步状态直接读取内嵌资产模块的统计，不再依赖独立资产服务。
pub async fn source_status(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let status = crate::assets::stats_value(&state).await?;
    Ok(Json(json!({"asset_url": Value::Null, "status": status})))
}

pub async fn source_sync(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let data = crate::assets::run_manual_sync(&state).await?;
    Ok(Json(data))
}

pub async fn confirm(
    State(state): State<AppState>,
    Json(request): Json<LinkRequest>,
) -> Result<Json<Value>, ApiError> {
    let (generation, rows) = preview(&state).await?;
    if generation != request.generation {
        return Err(ApiError::bad_request("资产批次已更新，请重新核对"));
    }
    let row = rows
        .iter()
        .find(|row| {
            row["client_id"] == request.client_id
                && row["part_kind"] == request.part_kind
                && row["serial"] == request.serial
        })
        .ok_or_else(|| ApiError::bad_request("部件已变化，请重新核对"))?;
    if row["duplicate"] == true {
        return Err(ApiError::bad_request(
            "多个部件使用相同序列号，无法区分，请先核对采集数据",
        ));
    }
    if row["shared_serial"] == true {
        return Err(ApiError::bad_request(
            "该显示器序列号出现在多台设备，请先核对设备迁移或采集数据",
        ));
    }
    let asset = row["candidates"]
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|item| item["asset"]["epandian_id"] == request.asset_id)
        })
        .map(|item| item["asset"].clone())
        .ok_or_else(|| ApiError::bad_request("候选资产已变化，请重新核对"))?;
    state.with_database(move |db| {
        let tx = db.transaction()?;
        let all_parts = parts(&tx)?;
        let matching = all_parts.iter().filter(|(id,_,kind,serial)| id == &request.client_id && kind == &request.part_kind && canonical_asset_serial(serial) == canonical_asset_serial(&request.serial)).count();
        if matching != 1 { return Err(ApiError::bad_request("部件已变化或序列号重复，请重新核对")); }
        if request.part_kind == "display" && all_parts.iter().any(|(id,_,kind,serial)| id != &request.client_id && kind == "display" && canonical_asset_serial(serial) == canonical_asset_serial(&request.serial)) { return Err(ApiError::bad_request("该显示器序列号出现在多台设备，请先核对")); }
        let existing = {
            let mut stmt = tx.prepare(
                "SELECT serial FROM component_asset_links WHERE client_id=?1 AND part_kind=?2",
            )?;
            stmt.query_map(params![request.client_id, request.part_kind], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        for serial in existing { if canonical_asset_serial(&serial) == canonical_asset_serial(&request.serial) { tx.execute("DELETE FROM component_asset_links WHERE client_id=?1 AND part_kind=?2 AND serial=?3", params![request.client_id,request.part_kind,serial])?; } }
        tx.execute("INSERT INTO component_asset_links(client_id,part_kind,serial,asset_id,asset_code,user_name,asset_serial,confirmed_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)", params![request.client_id,request.part_kind,request.serial,request.asset_id,asset["asset_code"].as_str(),asset["user_name"].as_str(),asset["serial_no"].as_str(),chrono::Utc::now().to_rfc3339()])?;
        // The device overview reads these fields from `clients`. Keep the
        // confirmed whole-device asset association visible there as well.
        if request.part_kind == "computer" {
            tx.execute(
                "UPDATE clients SET asset_code_override=?2,user_name_override=?3 WHERE client_id=?1 AND deleted_at IS NULL",
                params![
                    request.client_id,
                    asset["asset_code"].as_str().unwrap_or_default(),
                    asset["user_name"].as_str().unwrap_or_default(),
                ],
            )?;
        }
        crate::linkage::sync_legacy_confirmation(
            &tx,
            &request.client_id,
            &request.part_kind,
            &request.serial,
            &request.asset_id,
            asset["asset_code"].as_str(),
            asset["user_name"].as_str(),
            asset["serial_no"].as_str(),
        )?;
        tx.commit()?;
        Ok(())
    }).await?;
    Ok(Json(json!({"ok":true})))
}

pub async fn unlink(
    State(state): State<AppState>,
    Json(request): Json<UnlinkRequest>,
) -> Result<Json<Value>, ApiError> {
    state
        .with_database(move |db| {
            let tx = db.transaction()?;
            let existing = {
                let mut stmt = tx.prepare(
                    "SELECT serial FROM component_asset_links WHERE client_id=?1 AND part_kind=?2",
                )?;
                stmt.query_map(params![request.client_id, request.part_kind], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?
            };
            let mut changed = 0;
            for serial in existing {
                if canonical_asset_serial(&serial) == canonical_asset_serial(&request.serial) {
                    changed += tx.execute(
                        "DELETE FROM component_asset_links WHERE client_id=?1 AND part_kind=?2 AND serial=?3",
                        params![request.client_id, request.part_kind, serial],
                    )?;
                }
            }
            if changed == 0 {
                return Err(ApiError::not_found("关联"));
            }
            crate::linkage::release_legacy_confirmation(
                &tx,
                &request.client_id,
                &request.part_kind,
                &request.serial,
            )?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({"ok":true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert_success_run(db: &rusqlite::Connection, fetched: i64, kept: i64) -> i64 {
        db.execute(
            "INSERT INTO it_asset_sync_runs(started_at, finished_at, status, fetched, kept)
             VALUES('now','now','success',?1,?2)",
            params![fetched, kept],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_asset(
        db: &rusqlite::Connection,
        id: &str,
        code: &str,
        user: Option<&str>,
        serial: &str,
        name: &str,
        category: &str,
        run_id: i64,
    ) {
        db.execute(
            "INSERT INTO it_assets (
                epandian_id, asset, asset_code, asset_name, category, serial_no, user_name,
                synced_at, raw_json, last_seen_run_id, sync_presence
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'now', '{}', ?8, 'present')",
            params![
                id,
                format!("{name}（{code}）"),
                code,
                name,
                category,
                serial,
                user,
                run_id
            ],
        )
        .unwrap();
    }

    #[tokio::test]
    async fn component_confirmation_preserves_history_and_rejects_stale_generation() {
        let temp = tempfile::tempdir().unwrap();
        let db = crate::db::open(&temp.path().join("test.db")).unwrap();
        db.execute(
            "INSERT INTO clients(client_id,hostname,first_seen,last_seen) VALUES('c1','PC','now','now')",
            [],
        )
        .unwrap();
        let payload =
            json!({"serials":{"computer":{"serial":"COMPUTER123"},"displays":[{"serial":"DISPLAY123"}]}})
                .to_string();
        db.execute(
            "INSERT INTO snapshots(client_id,app_version,schema_version,uploaded_at,payload_json,payload_hash,changes_json) VALUES('c1','1',1,'now',?1,'hash','[]')",
            params![payload],
        )
        .unwrap();
        db.execute(
            "INSERT INTO client_assets(client_id,asset_code,match_state,synced_at) VALUES('c1','OLD','matched','now')",
            [],
        )
        .unwrap();
        let generation = insert_success_run(&db, 2, 2);
        insert_asset(
            &db,
            "asset-computer",
            "PC-1",
            Some("A"),
            "COMPUTER123",
            "电脑",
            "电脑",
            generation,
        );
        insert_asset(
            &db,
            "asset-display",
            "MON-1",
            Some("B"),
            "DISPLAY123",
            "显示器",
            "显示器",
            generation,
        );
        let state = AppState::new(
            db,
            [0; 32],
            [0; 32],
            crate::assets::ItAssetsConfig::default(),
            crate::nms::NmsRuntime::ephemeral(),
        );
        let (found, rows) = preview(&state).await.unwrap();
        assert_eq!(found, generation);
        assert_eq!(rows.len(), 2);

        {
            let db = state.database.lock().unwrap();
            db.execute(
                "INSERT INTO clients(client_id,hostname,first_seen,last_seen) VALUES('c2','PC2','now','now')",
                [],
            )
            .unwrap();
            let duplicate = json!({"serials":{"displays":[{"serial":"display-123"}]}}).to_string();
            db.execute(
                "INSERT INTO snapshots(client_id,app_version,schema_version,uploaded_at,payload_json,payload_hash,changes_json) VALUES('c2','1',1,'now',?1,'hash2','[]')",
                params![duplicate],
            )
            .unwrap();
        }
        let (_, duplicates) = preview(&state).await.unwrap();
        assert!(
            duplicates
                .iter()
                .find(|row| row["client_id"] == "c1" && row["part_kind"] == "display")
                .unwrap()["shared_serial"]
                == true
        );
        let blocked = LinkRequest {
            client_id: "c1".into(),
            part_kind: "display".into(),
            serial: "DISPLAY123".into(),
            asset_id: "asset-display".into(),
            generation,
        };
        assert!(confirm(State(state.clone()), Json(blocked)).await.is_err());
        state
            .database
            .lock()
            .unwrap()
            .execute("DELETE FROM clients WHERE client_id='c2'", [])
            .unwrap();
        let request = LinkRequest {
            client_id: "c1".into(),
            part_kind: "display".into(),
            serial: "DISPLAY123".into(),
            asset_id: "asset-display".into(),
            generation,
        };
        let _ = confirm(State(state.clone()), Json(request)).await.unwrap();
        {
            let db = state.database.lock().unwrap();
            assert_eq!(
                db.query_row(
                    "SELECT asset_code FROM client_assets WHERE client_id='c1'",
                    [],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
                "OLD"
            );
            assert_eq!(
                db.query_row(
                    "SELECT asset_code FROM component_asset_links WHERE client_id='c1'",
                    [],
                    |r| r.get::<_, Option<String>>(0)
                )
                .unwrap()
                .as_deref(),
                Some("MON-1")
            );
        }
        // 新的成功批次使旧 generation 失效，确认时要求重新核对。
        {
            let db = state.database.lock().unwrap();
            let next = insert_success_run(&db, 2, 2);
            db.execute(
                "UPDATE it_assets SET last_seen_run_id=?1 WHERE sync_presence='present'",
                params![next],
            )
            .unwrap();
        }
        let stale = LinkRequest {
            client_id: "c1".into(),
            part_kind: "computer".into(),
            serial: "COMPUTER123".into(),
            asset_id: "asset-computer".into(),
            generation,
        };
        assert!(confirm(State(state.clone()), Json(stale)).await.is_err());
        let _ = unlink(
            State(state),
            Json(UnlinkRequest {
                client_id: "c1".into(),
                part_kind: "display".into(),
                serial: "DISPLAY123".into(),
            }),
        )
        .await
        .unwrap();
    }
}
