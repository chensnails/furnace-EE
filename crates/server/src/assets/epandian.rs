//! 易盘点开放平台客户端：令牌缓存、资产与分类分页拉取、人员 OpenID 查询。
//!
//! 仅由资产同步流程调用。所有分页都校验总数与编号唯一性，避免上游异常分页
//! 静默覆盖本地台账。

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub const DEFAULT_BASE: &str = "https://openapi.epandian.com";

pub struct EpandianApi {
    client: reqwest::Client,
    base: String,
    app_id: String,
    app_secret: String,
    token: Option<(String, Instant)>,
}

enum Payload<'a> {
    Form(&'a [(&'a str, String)]),
    Json(&'a Value),
}

impl EpandianApi {
    pub fn new(
        base: &str,
        app_id: &str,
        app_secret: &str,
        timeout: Duration,
    ) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|error| format!("无法创建易盘点 HTTP 客户端：{error}"))?;
        Ok(Self {
            client,
            base: base.trim_end_matches('/').to_string(),
            app_id: app_id.to_string(),
            app_secret: app_secret.to_string(),
            token: None,
        })
    }

    fn encode_form(pairs: &[(&str, String)]) -> String {
        fn encode(value: &str) -> String {
            let mut out = String::with_capacity(value.len());
            for byte in value.bytes() {
                match byte {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                        out.push(byte as char)
                    }
                    _ => out.push_str(&format!("%{byte:02X}")),
                }
            }
            out
        }
        pairs
            .iter()
            .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
            .collect::<Vec<_>>()
            .join("&")
    }

    async fn access_token(&mut self, force: bool) -> Result<String, String> {
        if !force
            && let Some((value, expires)) = &self.token
            && *expires > Instant::now() + Duration::from_secs(120)
        {
            return Ok(value.clone());
        }
        let form = [
            ("appId", self.app_id.clone()),
            ("appSecret", self.app_secret.clone()),
        ];
        let response = self
            .client
            .post(format!("{}/auth/getAccessToken", self.base))
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body(Self::encode_form(&form))
            .send()
            .await
            .map_err(|error| format!("易盘点授权请求失败：{error}"))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .map_err(|_| format!("易盘点授权接口返回无效响应（HTTP {status}）"))?;
        if body.get("code").and_then(Value::as_i64) != Some(0) {
            let message = body
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            return Err(format!("授权失败: {message}"));
        }
        let token = body
            .get("data")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| "授权响应缺少令牌".to_string())?;
        // 上游令牌有效期约 2 小时，原实现按 115 分钟缓存。
        self.token = Some((
            token.clone(),
            Instant::now() + Duration::from_secs(115 * 60),
        ));
        Ok(token)
    }

    async fn send(&self, path: &str, token: &str, payload: Payload<'_>) -> Result<Value, String> {
        let request = self
            .client
            .post(format!("{}{path}", self.base))
            .header("accessToken", token);
        let response = match &payload {
            Payload::Form(pairs) => {
                request
                    .header(
                        reqwest::header::CONTENT_TYPE,
                        "application/x-www-form-urlencoded",
                    )
                    .body(Self::encode_form(pairs))
                    .send()
                    .await
            }
            Payload::Json(body) => request.json(body).send().await,
        }
        .map_err(|error| format!("易盘点接口请求失败：{error}"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("易盘点接口返回 HTTP {status}"));
        }
        response
            .json()
            .await
            .map_err(|_| format!("易盘点接口返回无效响应（HTTP {status}）"))
    }

    /// 携带令牌调用接口；上游返回 code=19 时强制刷新令牌并重试一次。
    async fn post_signed(&mut self, path: &str, payload: Payload<'_>) -> Result<Value, String> {
        for attempt in 0..2 {
            let token = self.access_token(attempt > 0).await?;
            let body = self
                .send(
                    path,
                    &token,
                    match &payload {
                        Payload::Form(pairs) => Payload::Form(pairs),
                        Payload::Json(value) => Payload::Json(value),
                    },
                )
                .await?;
            if attempt == 0 && body.get("code").and_then(Value::as_i64) == Some(19) {
                continue;
            }
            return Ok(body);
        }
        Err("易盘点令牌刷新失败".into())
    }

    pub async fn fetch_assets(&mut self) -> Result<Vec<Value>, String> {
        let mut page = 1usize;
        let mut all = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut expected: Option<usize> = None;
        loop {
            // 该接口只解析 x-www-form-urlencoded；JSON 会被静默忽略并重复返回第一页。
            let form = [
                ("pageIndex", page.to_string()),
                ("pageSize", "100".to_string()),
            ];
            let body = self
                .post_signed(
                    "/v1/openAssetCard/pageOpenAllAssetCard",
                    Payload::Form(&form),
                )
                .await?;
            if body.get("code").and_then(Value::as_i64) != Some(0) {
                let message = body
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                return Err(format!("资产拉取失败: {message}"));
            }
            let data = body.get("data").cloned().unwrap_or(Value::Null);
            let rows = data
                .get("dataList")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let total =
                data.get("totalSize")
                    .and_then(Value::as_i64)
                    .filter(|value| *value >= 0)
                    .ok_or_else(|| "资产分页缺少有效总数".to_string())? as usize;
            let expected = *expected.get_or_insert(total);
            if total != expected {
                return Err("资产总数在分页期间变化，请重试".into());
            }
            let mut page_ids = Vec::with_capacity(rows.len());
            for row in &rows {
                let id = row
                    .get("id")
                    .filter(|value| !value.is_null())
                    .map(string_value)
                    .unwrap_or_default();
                page_ids.push(id);
            }
            if page_ids.iter().any(|id| id.is_empty())
                || page_ids.iter().collect::<HashSet<_>>().len() != page_ids.len()
                || page_ids.iter().any(|id| seen.contains(id))
            {
                return Err("资产分页存在缺失或重复编号，请重试".into());
            }
            seen.extend(page_ids);
            all.extend(rows);
            if all.len() == expected {
                return Ok(all);
            }
            if all.is_empty() || all.len() > expected {
                return Err("资产分页未完整返回，请重试".into());
            }
            page += 1;
        }
    }

    pub async fn fetch_categories(
        &mut self,
    ) -> Result<(HashMap<String, Value>, HashMap<String, Value>), String> {
        let mut page = 1usize;
        let mut by_id = HashMap::new();
        let mut by_code = HashMap::new();
        let mut expected: Option<usize> = None;
        loop {
            let body = serde_json::json!({"pageIndex": page, "pageSize": 100});
            let response = self
                .post_signed("/v1/category/queryCategoryList", Payload::Json(&body))
                .await?;
            if response.get("code").and_then(Value::as_i64) != Some(0) {
                let message = response
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                return Err(format!("分类拉取失败: {message}"));
            }
            let data = response.get("data").cloned().unwrap_or(Value::Null);
            let rows = data
                .get("dataList")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let total =
                data.get("totalSize")
                    .and_then(Value::as_i64)
                    .filter(|value| *value >= 0)
                    .ok_or_else(|| "分类分页缺少有效总数".to_string())? as usize;
            let expected = *expected.get_or_insert(total);
            if total != expected {
                return Err("分类总数在分页期间变化，请重试".into());
            }
            for row in rows {
                let id = row
                    .get("categoryId")
                    .filter(|value| !value.is_null())
                    .map(string_value)
                    .unwrap_or_default();
                if id.is_empty() || by_id.contains_key(&id) {
                    return Err("分类分页存在缺失或重复编号，请重试".into());
                }
                let code = row
                    .get("categoryCode")
                    .filter(|value| !value.is_null())
                    .map(string_value)
                    .unwrap_or_default();
                by_id.insert(id, row.clone());
                by_code.insert(code, row);
            }
            if by_id.len() == expected {
                return Ok((by_id, by_code));
            }
            if by_id.len() > expected {
                return Err("分类分页未完整返回，请重试".into());
            }
            page += 1;
        }
    }
}

/// 以字符串形式读取 JSON 标量，供分类树与人员缓存键使用。
pub fn string_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// 按邮箱、工号、姓名顺序查询企业人员服务的 `open_id`。
pub async fn lookup_person_open_id(
    client: &reqwest::Client,
    url: &str,
    field: &str,
    value: &str,
) -> Option<String> {
    let mut target = reqwest::Url::parse(url).ok()?;
    target
        .query_pairs_mut()
        .append_pair("q", value)
        .append_pair("field", field);
    let response = client
        .get(target)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    let body: Value = response.json().await.ok()?;
    let data = body.get("data").unwrap_or(&body);
    data.get("open_id")
        .filter(|item| !item.is_null())
        .map(string_value)
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 表单编码保留安全字符并转义特殊字符() {
        assert_eq!(
            EpandianApi::encode_form(&[("appId", "a b/c+d".into()), ("pageSize", "100".into())]),
            "appId=a%20b%2Fc%2Bd&pageSize=100"
        );
    }

    #[test]
    fn 标量转字符串() {
        assert_eq!(string_value(&Value::String("x".into())), "x");
        assert_eq!(string_value(&Value::from(12)), "12");
        assert_eq!(string_value(&Value::Null), "");
    }
}
