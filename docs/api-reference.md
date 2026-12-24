# Furnace EE API 说明

本文对应当前服务端实现。接口以代码中的 Axum 路由为准；在线 OpenAPI JSON：`GET /api/openapi.json`，浏览器文档页：`GET /api-docs`。

## 1. 基本信息

- 默认服务地址：`http://<服务器地址>:8787`
- 外部集成建议使用版本化前缀：`/api/v1`
- 字符编码：UTF-8；JSON 请求使用 `Content-Type: application/json`
- 时间：RFC 3339 字符串，服务端通常返回 UTC 时间
- HTTPS：服务本体监听 HTTP；跨不可信网络使用 HTTPS 反向代理
- 成功响应通常为 JSON。参数错误、未授权、资源不存在等错误格式为 `{"error":"错误说明"}`

## 2. 认证和令牌

### 2.1 外部 API 令牌

登录 Web 管理界面，进入“接口”页面创建 API 令牌。令牌只在创建时返回一次，服务端数据库只保存摘要；请立即复制并放入安全的密钥存储。请求使用：

```http
Authorization: Bearer furnace_<令牌>
```

版本化只读 API 接受有效 API 令牌。为兼容既有部署，也兼容服务端令牌 Bearer 和管理员 Basic 凭据；第三方集成应使用独立 API 令牌，并只授予调用方所需的访问能力。撤销 API 令牌会立即使其失效。

### 2.2 管理接口

`/api/admin/*` 仅接受管理员 Basic 认证：

```http
Authorization: Basic <base64(用户名:密码)>
```

不应在浏览器代码、脚本仓库或日志中硬编码管理员密码。

### 2.3 agnet 凭据

每个 agnet 安装密钥由“agnet管理”生成。探针上传与任务接口使用：

```http
Authorization: Bearer <agnet安装密钥>
```

探针密钥与面向外部集成的 API 令牌用途不同，不要混用。

## 3. 版本化外部 API（`/api/v1`）

以下路径均以服务地址加 `/api/v1` 为前缀。

| 方法 | 路径 | 说明 | 主要响应 |
| --- | --- | --- | --- |
| GET | `/operations/summary` | 运维健康汇总 | `generated_at`、`endpoints`、`health_score`、`alerts`、`tasks` |
| GET | `/clients` | 设备列表 | `{ "clients": [...] }`；带 ETag，可使用 `If-None-Match` |
| GET | `/clients/{id}` | 设备摘要与快照目录 | `{ "client": {...}, "snapshots": [...] }` |
| GET | `/clients/{id}/snapshots/{snapshot_id}` | 指定设备的完整硬件快照与字段变更 | `{ "snapshot": {...}, "payload": {...}, "changes": [...] }` |
| GET | `/clients/{id}/telemetry?limit=120` | 实时遥测历史 | `{ "latest": ..., "samples": [...], "backfill": [...] }` |
| GET | `/clients/{id}/events` | 单设备事件 | `{ "events": [...] }` |
| GET | `/clients/{id}/network-statistics/samples?period=day` | 网络、在线与连通性统计样本 | 按设备及时间范围汇总的统计 JSON |
| GET | `/search?q=<关键词>` | 搜索最新及历史快照 | 最新和历史命中的设备标识集合 |
| GET | `/events` | 全局事件 | `{ "events": [...] }` |
| GET | `/alerts` | 当前告警 | `{ "alerts": [...] }` |
| GET | `/it-assets/dashboard` | 资产看板统计 | `total`、`used`、`normal`、`unassigned` 及分类/品牌/资产状态/设备状态/部门/位置/购置年份分布 |
| GET | `/it-assets/stats` | 资产同步状态 | 台账数量、最近同步批次、批次存在情况、同步计划与配置状态 |
| GET | `/it-assets/filters` | 资产筛选项 | 分类、品牌、资产状态、设备状态、部门、位置候选值 |
| GET | `/it-assets/assets` | 资产分页查询 | `{total, generation, items}`；`q` 匹配资产编号/名称/编码/序列号/使用人，另支持逗号分隔多值筛选、`location=prefix:<路径>`、`presence`、`page`、`page_size`；`generation` 过期返回 409 |
| GET | `/it-assets/assets/{id}` | 资产详情 | 资产台账字段及易盘点原始 `raw` |

`period` 支持 `point`、`day`、`week`、`month`；分别按约 1 小时、1 天、7 天、30 天取样。`limit` 缺省为 120，服务端会限制历史读取规模。`q` 最长 512 字节。

资产接口（`/it-assets/*`）返回内置资产系统最近成功同步批次的台账数据：`presence` 可取 `present`、`missing`、`unknown`；多值筛选项用逗号分隔（如 `category=笔记本,台式机`）；`location=prefix:总部` 匹配该前缀及其子位置。分页查询传回上一页返回的 `generation`，服务端在批次变化时返回 409，客户端应从第一页重新读取。

### 3.1 设备列表字段

设备摘要字段以实际采集和服务端补充值为准，可能包括：

- 身份：`client_id`、`hostname`、`note`、`client_kind`
- 设备与系统：`manufacturer`、`model`、`os_name`、`app_version`
- 时间与版本：`first_seen`、`last_seen`、`snapshot_count`、`part_change_versions`
- 最近遥测：`telemetry_at`、`cpu_percent`、`memory_percent`
- 网络检索值：`ip_addresses`、`mac_addresses`（有值时返回）
- 资产信息：`asset_code`、`user_name`、`asset_match_state`、`asset_matched_serial`、`asset_synced_at`；模糊匹配候选以 `asset_suggestion_*` 字段返回，仍需管理员确认

完整硬件、序列号及采集异常放在快照 `payload` 内。其结构以 `furnace-protocol::UploadPayload`、`hwinfo::HardwareInfo`、`hwinfo::SerialInfo` 定义为准；不要假设所有操作系统或旧版本探针都有所有字段。

### 3.2 设备详情中的完整硬件、序列号和软件清单

`GET /api/v1/clients/{id}` 是轻量设备详情，返回设备摘要 `client` 和快照目录 `snapshots`。需要完整设备数据时，先从 `snapshots` 选择一个 `id`，再请求：

```http
GET /api/v1/clients/{client_id}/snapshots/{snapshot_id}
Authorization: Bearer furnace_<令牌>
```

该接口响应结构：

```json
{
  "snapshot": {
    "id": 123,
    "client_id": "<设备标识>",
    "app_version": "2.0.7",
    "uploaded_at": "2026-12-18T08:30:00Z",
    "change_count": 0,
    "duplicate": false
  },
  "payload": {
    "schema_version": 1,
    "client_id": "<设备标识>",
    "app_version": "2.0.7",
    "client_kind": "probe",
    "hardware": { "...": "字段见下表" },
    "serials": { "...": "字段见下表" }
  },
  "changes": []
}
```

上例 `hardware` 和 `serials` 的省略内容用于说明结构，不是字面 JSON 字段。`payload` 对应 `UploadPayload`；客户端版本不同或采集权限/驱动不同时，可选值可能为 `null`、空数组，旧快照也可能缺少新增字段。

#### 硬件配置：`payload.hardware`

| 字段 | 类型 | 内容 |
| --- | --- | --- |
| `computer` | 对象或 `null` | 整机 `manufacturer`、`model` |
| `cpu` | 对象或 `null` | `name`、`vendor`、`cores`、`threads`、`base_mhz`、`max_mhz`、`socket`、`caches[]`、`features[]`。缓存字段为 `level`、`kind`、`size_kb`、`count` |
| `motherboard` | 对象或 `null` | `manufacturer`、`product`、`bios_vendor`、`bios_version`、`bios_date` |
| `memory` | 对象或 `null` | `total_bytes`、`channels`、`modules[]`。内存条字段为 `slot`、`capacity_bytes`、`kind`、`rated_mts`、`configured_mts`、`manufacturer`、`part_number` |
| `gpus[]` | 对象数组 | 每块显卡的 `name`、`vendor`、`vram_bytes`、`driver_version`、`driver_date` |
| `disks[]` | 对象数组 | 每块磁盘的 `model`、`size_bytes`、`media`、`bus`、`health`、`letters[]`、`partitions[]`、`health_detail`。分区字段为 `letter`、`total_bytes`、`free_bytes` |
| `disks[].health_detail` | 对象或 `null` | `source`、`power_on_hours`、`power_cycles`、`written_bytes`、`read_bytes`、`life_left_percent`、`unsafe_shutdowns`、`media_errors`、`critical_warning`、`reallocated_sectors`、`pending_sectors`、`uncorrectable_sectors`、`temperature_celsius`、`temperature_max_celsius`、`read_errors_uncorrected`、`write_errors_uncorrected`、`wear_percent`。SMART/可靠性计数器不一定都可用 |
| `displays[]` | 对象数组 | 每台显示器的 `name`、`manufacturer`、`width`、`height`、`refresh_hz`、`diagonal_inch`、`primary`、`manufactured`、`serial`、`serial_source`、`product_code`、`pnp_id`、`edid_version`、`width_mm`、`height_mm`、`native_width`、`native_height`、`input_type`、`gamma` |
| `network[]` | 对象数组 | 每个物理网卡的 `name`、`interface_index`、`connected`、`speed_mbps`、`mac_address`、`ip_addresses[]`、`wifi`。Wi-Fi 字段为 `ssid`、`channel`、`frequency_mhz`、`signal_percent`、`rx_mbps`、`tx_mbps` |
| `audio[]` | 对象数组 | 声卡 `name` |
| `os` | 对象或 `null` | `name`、`display_version`、`build`、`install_date`、`arch`、`hostname` |
| `installed_programs[]` | 对象数组 | 软件清单，详见下节 |
| `hotfixes[]` | 对象数组 | Windows 补丁记录：`id`、`description`、`installed_on` |
| `battery` | 对象或 `null` | `name`、`design_mwh`、`full_mwh`、`wear_percent`、`state`、`charge_power_w`、`discharge_power_w` |
| `errors[]` | 对象数组 | 采集错误：`section`、`message` |
| `collection_status[]` | 对象数组 | 分项采集状态：`section`、`state`、可选 `detail`。`state` 为 `success`、`empty`、`timeout`、`permission_denied` 或 `failed` |
| `collected_at` | 字符串 | 硬件快照采集本地时间，格式 `YYYY-MM-DD HH:MM:SS` |
| `elapsed_ms` | 整数 | 硬件快照采集耗时（毫秒） |

磁盘大小/容量/空间和网速字段单位分别见字段名：字节为 `*_bytes`，内存速率为 MT/s，网卡链路速率为 Mbps。显示器 `width`/`height` 为当前分辨率像素，`native_width`/`native_height` 为 EDID 首选分辨率，面板尺寸由 `width_mm`/`height_mm` 表示。

#### 序列号：`payload.serials`

| 字段 | 类型 | 内容 |
| --- | --- | --- |
| `system_uuid` | 字符串或 `null` | SMBIOS 系统 UUID；属于整机识别线索，不是可更换部件序列号 |
| `computer` | 对象或 `null` | 整机序列号对象：`name`、`serial` |
| `motherboard` | 对象或 `null` | 主板序列号对象：`name`、`serial` |
| `bios` | 对象或 `null` | BIOS 序列号对象：`name`、`serial` |
| `disks[]` | 对象数组 | 磁盘序列号对象：`name`、`serial` |
| `memory[]` | 对象数组 | 内存条序列号对象：`name`、`serial` |
| `displays[]` | 对象数组 | 显示器序列号对象：`name`、`serial` |
| `errors[]` | 对象数组 | 序列号采集异常：`section`、`message` |
| `collection_status[]` | 对象数组 | 序列号分项采集状态：`section`、`state`、可选 `detail` |
| `serial_evidence[]` | 对象数组 | 序列号来源依据：`section`、`source`、`serial`、`selected`；可用于排查多个来源的取舍 |
| `collected_at` | 字符串 | 序列号采集本地时间，格式 `YYYY-MM-DD HH:MM:SS` |
| `elapsed_ms` | 整数 | 序列号采集耗时（毫秒） |

#### 软件清单：`payload.hardware.installed_programs`

软件清单是硬件快照中的数组，每项字段如下：

| 字段 | 类型 | 内容 |
| --- | --- | --- |
| `name` | 字符串或 `null` | Windows 已安装程序显示名称 |
| `version` | 字符串或 `null` | 软件版本 |
| `publisher` | 字符串或 `null` | 发布者/厂商 |
| `installed_on` | 字符串或 `null` | 安装日期，采集到时为 `YYYY-MM-DD` |
| `source` | 字符串，可省略 | 程序来源：省略或 `registry` 表示注册表卸载项，`appx` 表示应用商店包（AppX/MSIX，无 `installed_on`） |

agnet 从 Windows 注册表的卸载信息采集清单，不会为了读取清单触发 MSI 自修复；2.2.4 起还会单独枚举应用商店包并标记 `source="appx"`，其 `name` 为包名（如 `Microsoft.MSPaint`）、`publisher` 为发布者 `CN` 段。空数组可能表示设备未安装可列出的程序，也可能是采集失败或旧快照没有该字段；请同时检查 `hardware.collection_status` 和 `hardware.errors`，不要仅凭空数组判断“未安装”。

如只需要按软件汇总的服务器视图，可调用兼容接口 `GET /api/software`（聚合项含 `source`）；如需核验规则，请使用管理接口 `GET /api/admin/software-baselines/results`（软件基线只匹配注册表来源，忽略 `source="appx"`）。两者不是设备完整快照的替代品。

`changes[]` 是服务端比较的部件序列号变化记录，字段为 `path`、`kind`、`before`、`after`。快照清单也包含 `change_count` 和 `duplicate`。

### 3.3 调用示例

```bash
curl -H 'Authorization: Bearer furnace_<令牌>' \
  'http://<服务器地址>:8787/api/v1/clients'

curl -H 'Authorization: Bearer furnace_<令牌>' \
  'http://<服务器地址>:8787/api/v1/clients/<client_id>/telemetry?limit=120'
```

PowerShell 示例：

```powershell
$headers = @{ Authorization = 'Bearer furnace_<令牌>' }
Invoke-RestMethod 'http://<服务器地址>:8787/api/v1/clients' -Headers $headers
```

## 4. 兼容及探针接口（`/api`）

这些路径由桌面端、agnet 或旧版集成使用。新集成优先使用 `/api/v1`；不要仅凭本节路径就认为接口适合第三方调用。

| 方法 | 路径 | 用途 |
| --- | --- | --- |
| POST | `/api/upload` | 上传完整硬件快照与序列号（`UploadPayload`） |
| GET | `/api/clients` | 设备列表，ETag 缓存 |
| GET | `/api/clients/{id}` | 设备详情和快照目录 |
| GET | `/api/snapshots/{id}` | 快照完整负载及变更 |
| GET | `/api/compare?from=<快照ID>&to=<快照ID>` | 对比快照 |
| GET | `/api/clients/{id}/telemetry?limit=120` | 遥测历史 |
| POST | `/api/telemetry` | 上报 `TelemetryPayload` |
| GET | `/api/clients/{id}/network-statistics/samples?period=day` | 网络统计样本 |
| GET | `/api/clients/{id}/changes` | 设备部件序列号变更 |
| GET | `/api/clients/{id}/events` | 设备事件 |
| GET | `/api/clients/{id}/agent-errors` | 探针采集异常 |
| GET | `/api/clients/{id}/agnet-status` | agnet 服务状态 |
| GET | `/api/events` | 全局事件 |
| GET | `/api/alerts` | 当前告警 |
| GET | `/api/software` | 软件清单汇总 |
| GET | `/api/search?q=<关键词>` | 快照搜索 |
| POST | `/api/probe/policy` | agnet 获取自动更新策略 |
| POST | `/api/probe/tasks` | agnet 领取待执行任务 |
| POST | `/api/probe/tasks/{id}/result` | agnet 回报任务结果 |
| GET | `/api/probe/asset` | agnet 获取资产匹配数据 |
| GET | `/api/probe/asset/metadata` | 资产匹配元数据 |
| GET | `/api/update/check` | 检查客户端更新 |
| GET | `/api/probe/install/{platform}/{token}?server_url=<地址>` | 获取对应平台安装脚本 |

`POST /api/upload` 请求体为 `UploadPayload`：`schema_version`、`client_id`、`app_version`、`client_kind`、`hardware`、`serials`。成功返回 `snapshot_id`、`uploaded_at`、`changes` 和 `duplicate`。

`POST /api/telemetry` 请求体为 `TelemetryPayload`，重点字段有 `schema_version`、`client_id`、`agent_version`、`collected_at`、`uptime_seconds`、`cpu`、`memory`、`gpus`、`temperatures`、`battery`、`disks`、`disk_io`、`network`、`wifi`、`connectivity`、`recent_errors` 和断网补传 `backfill`。可选硬件/传感器数据在不可用时可能为空或省略。时间应使用 RFC 3339 UTC。

探针任务种类：`collect`、`update`、`restart`、`diagnostics`、`network_test`、`service_status`。

## 5. 管理 API（`/api/admin`）

这些接口需要管理员 Basic 认证，供 Web 管理界面使用；其中大多数会修改配置或设备数据，不应使用外部 API 令牌调用。

| 方法 | 路径 | 用途 |
| --- | --- | --- |
| GET | `/operations/summary` | 运维汇总 |
| GET | `/collection-quality` | 探针采集质量与版本分布；每台设备含 `policy_checked_at`、`update_checked_at`、`update_error`（2.2.4 起 agnet 上报的上次更新检查结果），版本汇总含 `update_errors` |
| GET | `/identity/candidates` | 疑似重复设备 |
| GET/POST | `/identity/distinct` | 查看/记录“不同设备”判定；POST `{left_id,right_id}` |
| DELETE | `/identity/distinct/{id}` | 撤销判定 |
| GET/POST | `/identity/merges` | 查看/合并重复设备；POST `{source_id,target_id}` |
| POST | `/identity/merges/{id}/undo` | 撤销设备合并 |
| GET/PUT | `/agnet-proxy` | 查看/保存 GitHub 下载加速配置 |
| GET/POST | `/probe-keys` | 列出/创建 agnet 密钥；创建字段 `name,scope,server_url,auto_update` |
| GET/PUT/DELETE | `/probe-keys/{id}` | 查看、改自动更新策略、撤销密钥 |
| POST | `/probe-keys/{id}/recover` | 恢复密钥；请求 `{token}` |
| GET/POST | `/api-tokens` | 列出/创建外部 API 令牌；创建 `{name}`，明文只返回一次 |
| DELETE | `/api-tokens/{id}` | 撤销 API 令牌 |
| GET/PUT | `/alert-rules` | 读取/保存告警规则 |
| GET/POST/DELETE | `/groups`, `/groups/{id}` | 分组管理；创建 `{name,color?}` |
| POST/DELETE | `/groups/{id}/members` | 加入/移出设备；请求 `{client_id}` |
| GET/POST/DELETE | `/tags`, `/tags/{id}` | 标签管理；创建 `{name,color?}` |
| POST/DELETE | `/tags/{id}/members` | 添加/移除设备标签；请求 `{client_id}` |
| GET/POST | `/tasks` | 查看/创建批量任务；创建 `{kind,client_ids}`，最多 500 个设备 |
| GET | `/tasks/{id}/targets` | 批量任务的目标及执行结果 |
| POST | `/tasks/{id}/retry-failed` | 重试失败目标 |
| GET/POST | `/software-baselines` | 软件基线规则；创建 `{name,program_name,required_version,mode}` |
| GET | `/software-baselines/results` | 各设备规则核验结果 |
| DELETE | `/software-baselines/{id}` | 删除基线规则 |
| POST | `/alerts/{client_id}/{kind}/ack` | 确认告警；请求 `{note}` |
| GET | `/alert-history` | 告警历史 |
| GET | `/audit` | 管理操作审计 |
| GET/PUT | `/retention` | 读取/保存保留策略 |
| DELETE | `/clients/{id}` | 删除设备 |
| PUT | `/clients/{id}/note` | 保存设备备注；请求 `{note}` |
| PUT | `/clients/{id}/asset-overrides` | 保存本地资产覆盖值；请求 `{asset_code,user_name}` |
| GET | `/assets/components` | 查看部件资产匹配候选 |
| POST | `/assets/components/confirm` | 确认部件关联 |
| POST | `/assets/components/unlink` | 解除部件关联 |
| GET | `/assets/source-status` | 查看内置资产系统同步状态（与 `/it-assets/stats` 同源） |
| POST | `/assets/source-sync` | 触发内置资产系统同步（与 `/it-assets/sync` 等价） |
| GET | `/subsystems` | 四大子系统总览与关键指标 |
| GET | `/it-assets/dashboard` | 资产看板统计 |
| GET | `/it-assets/stats` | 资产同步状态 |
| GET | `/it-assets/filters` | 资产筛选项 |
| GET | `/it-assets/assets` | 资产分页查询（批次保护） |
| GET | `/it-assets/assets/{id}` | 资产详情（含原始数据） |
| GET | `/it-assets/sync-runs` | 同步记录（`limit` 1–100） |
| GET/PUT | `/it-assets/sync-settings` | 读取/保存同步计划；PUT `{frequency, weekday, hour, minute}` |
| POST | `/it-assets/sync` | 立即同步资产；已有同步运行中返回 409 |
| GET | `/entities/device/{client_id}` | 设备 360 视图：主机资产、部件数量、候选资产、当前/历史 IP、联动异常 |
| GET | `/entities/asset/{epandian_id}` | 资产 360 视图：关联设备、当前 IP、联动异常 |
| GET | `/search` | 全局搜索设备、资产与 IP（`q`，分组返回） |
| POST | `/linkage/reconcile` | 立即执行一次联动对账 |
| GET | `/linkage/anomalies` | 联动异常列表（`status` 取 `open`/`resolved`/`ignored`/`all`，`limit` 1–500；返回 `subject_name` 与 `detail.client_names`） |
| POST | `/linkage/anomalies/{id}/ignore` | 忽略联动异常（保留记录，后续对账维持 `ignored`） |
| POST | `/linkage/anomalies/{id}/reopen` | 恢复联动异常为 `open`，随下次对账重新判定 |
| POST/DELETE | `/linkage/device-asset` | 人工确认/解除设备-资产关联 |
| POST/DELETE | `/linkage/device-address` | 人工绑定/解除设备-IP 地址 |
| POST | `/update/install` | 管理端触发更新操作 |

资产确认请求需包含 `client_id`、`part_kind`、`serial`、`asset_id`、`generation`。`generation` 是预览批次标识；候选或采集数据变化时，服务端会拒绝过期确认。模糊匹配只生成候选，确认前不会写入正式关联。

### 5.1 设备 / 资产 / IP 联动接口

联动数据由三张表承载：`device_asset_links`（设备-资产关联）、`device_ip_bindings`（设备-地址绑定）与 `linkage_anomalies`（联动异常）。设备快照与遥测上报时写入地址观测；资产同步与 IP 扫描完成后自动对账；服务端每 5 分钟还会执行一次定时对账。首次启动会回填旧 `component_asset_links`、`client_assets` 与 `asset_code_override` 中的确认关系。

- **人工确认/解除设备-资产**：`POST /api/admin/linkage/device-asset`，请求 `{client_id, epandian_id, scope?, part_kind?, serial?}`；`scope` 为 `host`（默认 `part_kind=computer`）或 `component`。主机确认会同步写入 `asset_code_override` 与 `user_name_override`，并解除同设备其他主机关联；若该资产已被其他设备人工确认关联则返回 409 并提示原设备名称，需先解除原关联。`DELETE` 使用相同字段。设备详情「资产与地址」提供「手动关联资产」弹窗，调用 `/api/admin/it-assets/assets?q=…` 检索台账（支持 `epandian_id`）后提交此接口。
- **人工绑定/解除地址**：`POST /api/admin/linkage/device-address`，请求 `{client_id, address, network_id?, mac?}`；若该地址已活跃绑定到其他设备返回 409。`DELETE` 请求 `{client_id, address}`。
- **现有接口追加字段**：`/api/admin/it-assets/assets` 每行追加 `linkage`（单个关联设备摘要：`client_id, device_name, online, state, source, confidence, ip`）；`/api/admin/it-assets/assets/{id}` 追加 `linkage: {devices, anomalies}`；`/api/admin/ipam/addresses` 每行追加 `link: {client_id, device_name, online, mac, adapter, virtual, source, confidence, state, first_seen, last_seen, asset_epandian_id, asset_code, asset_name, asset_user}`；设备 360 视图的 `current_ips`/`history_ips` 同样包含 `adapter` 与 `virtual`。
- **匹配与异常规则**：仅当设备硬件序列号（规范化后至少 8 位，过滤占位值）在设备间唯一且精确命中在用资产时生成 `suggested` 关联；人工确认优先且对账不会覆盖；资产缺失时关联变为 `stale`，恢复后回到 `suggested`/`confirmed`。异常类型包括 `asset_missing_online`、`serial_mismatch`、`asset_user_mismatch`、`ip_conflict`、`shared_mac`，未再检出时自动置为 `resolved`；`ignored` 保持忽略直到调用 `reopen`。`shared_mac` 的 `subject_type=mac`、`subject_id` 为归一化 MAC，`detail` 含 `clients`/`client_names`/`addresses`/`window_hours`（2 小时），提示多台设备在短时间窗口内观测到同一物理网卡，需核对是否为克隆镜像或快速换插。
- **同一 MAC 换机接管**：对账时按 `mac` 归并活跃且非虚拟的绑定，同一 MAC 仅保留最近观测设备为 `active`，其余设备上的旧绑定置为 `stale`，不再参与 `ip_conflict` 判定；外接 USB/Type-C 网卡先后插入不同设备并获得同一地址时不会持续误报 IP 冲突。
- **虚拟网卡与冲突判定**：遥测按 `payload.network[].name` 与 MAC 识别虚拟/隧道网卡（Hyper-V/WSL 的 `vEthernet`/`vSwitch`、`VMware`/`VMnet`、`VirtualBox`/`Host-Only`、VPN/隧道关键字，以及 `0A:00:27`、`08:00:27`、`00:50:56`、`00:0C:29`、`00:05:69`、`00:1C:14`、`00:15:5D`、`00:16:3E`、`52:54:00`、`02:42:*`、`00:FF:*` 等 MAC 前缀），写入 `device_ip_bindings.virtual=1` 并保留 `adapter`。虚拟网卡绑定不参与 `ip_conflict` 检测；外接 USB 网卡等真实网卡仍正常判定。绑定过期（7 天未观测）仅对非人工绑定生效。
- **软删除与身份合并**：对账会释放 `clients.deleted_at` 非空设备（含历史软删除/合并源）的活跃关联与绑定。快照上传（`/upload`）与遥测上报解析到已停用设备时返回 `410`。人工合并设备时，人工确认的资产关联与手工地址绑定迁移至目标设备并记录 `merged_from`；撤销合并时迁回并清除标记；自动关联与观测绑定按合并/撤销后的快照与遥测重建。`POST/DELETE /api/admin/linkage/anomalies/{id}/*` 与合并/删除操作均写入审计日志。
- **兼容投影**：旧 `/api/admin/assets/components/confirm` 与 `/unlink` 会同步写入/解除新关联表，旧接口行为不变。

### 5.2 网络管理（NMS，LibreNMS 集成模式）接口

v2.4.0 起 `/api/admin/nms/*` 对接现有 LibreNMS 只读 API，同步设备、端口、LLDP 链路、FDB 地址表与告警快照；v2.5.0 增加终端接入端口定位，v2.5.1 增加接入终端的具体使用人关联，v2.6.0 增加统一告警、运维清单与资产对账。采集、RRD 趋势与告警规则由 LibreNMS 负责，Furnace 提供资产/IPAM/终端关联与统一门户。所有接口需要管理员 Basic 认证，写操作写入管理审计日志。

| 方法 | 路径 | 用途 |
| --- | --- | --- |
| GET | `/nms/overview` | 总览：`settings`、`devices{total,up,down,linked_assets}`、`interfaces{physical_total,physical_up,physical_down}`、`links{active}`、`alerts{active,acknowledged}`、`access{fdb_entries,mac_addresses,active_ports,known_macs,total_client_macs,owner_matched_macs,coverage_percent,fdb_synced_at}`、`recent_devices`、`recent_alerts`、`down_ports`、`synced_at` |
| GET | `/nms/devices` | 同步设备列表；查询 `q`、`status=up|down`、`type=switch|router|firewall|ap|server|other`、`linked=yes|no`；返回 `{items, total}` |
| GET | `/nms/devices/{id}` | 设备详情 `{device, device_url, ports_url}`；`device_url` / `ports_url` 为 LibreNMS Web 深链 |
| PUT | `/nms/devices/{id}/asset` | 人工关联/解除资产；请求 `{asset_code}`（匹配 `it_assets.asset_code` 或 `epandian_id`，留空表示解除），置 `asset_override=1` 不被同步覆盖 |
| GET | `/nms/devices/{id}/interfaces` | 端口列表；`include_virtual=1` 包含虚拟接口；返回 `{items, total, down, physical_total, ports_url, live_ttl_sec}`，实时速率/利用率/错包按需从 LibreNMS 读取并缓存 60 秒 |
| GET | `/nms/alerts` | 告警列表；`status=active|acknowledged|resolved|all`（默认 `active`）、`severity`、`device_id`；返回 `{items, total, active}`，最多 500 条 |
| POST | `/nms/alerts/{id}/ack` | 本地确认活动告警；请求 `{note?}`（最多 500 字），只记录确认人与时间，不关闭 LibreNMS 告警 |
| GET | `/nms/unified-alerts` | 统一告警（v2.6.0）：只读合并 `nms_alerts` 与终端 `device_alerts` 的活动告警；`source=all|network|client`、`status=all|pending|acknowledged`、`q` 关键词；返回 `{items, total, counts{network,client,pending,acknowledged}, synced_at}`，条目含 `uid, source, target, rule, severity, status, timestamp, message, ack_endpoint` |
| GET | `/nms/operations` | 运维清单与资产对账（v2.6.0）：`include_idle=1` 包含空闲预留 Down 口；返回 `down_ports{items, attention, idle_suppressed, include_idle, by_device}`、`unlinked_devices`（含 `serial_missing`、`suspect_non_network`、`asset_candidate`）、`reconciliation{unlinked, serial_missing, suspect_non_network, overrides, duplicate_asset, serial_mismatch, ipam_hint_unlinked}` |
| GET | `/nms/high-utilization` | 高利用率端口 TopN（v2.6.0）：按需读取 LLDP 上联口与 FDB 高扇出端口的实时速率（最多 60 个候选，复用 60 秒缓存）；`limit` 1–50（默认 20）、`threshold` 1–100（默认 70）；返回 `{items, total, candidates, fetched, threshold, live_ttl_sec}` |
| GET | `/nms/links` | LLDP 链路列表；`device_id` 可选，返回 `{items, total}` |
| GET | `/nms/access` | 终端 → 接入交换机端口与使用人定位；`q` 为 IP、MAC（任意分隔符）、主机名、使用人/工号/部门或资产线索，`limit` 1–200（默认 50）；返回 `{query, summary, total, primary_total, items}` |
| GET | `/nms/devices/{id}/access` | 单台交换机端口 → 终端反查；`limit` 1–200（默认 50）；返回 `{device_id, total, active_ports, items}` |
| GET/PUT | `/nms/settings` | 读取/保存接入配置：请求 `{base_url, sync_interval_sec, token?}`；返回 `base_url`、`sync_interval_sec`、`token_configured`、`token_masked`、`last_sync_at`、`last_sync_status`、`last_sync_error`、`server_version`、`server_devices`、`server_ports`、`server_sensors`、`encryption`、`api_mode` |
| POST | `/nms/settings/test` | 测试 LibreNMS 连接；请求 `{base_url?, token?}`（留空使用已保存配置），返回 `{ok, version, devices, ports, sensors}` |
| POST | `/nms/sync` | 立即执行一次只读同步，返回 `{ok, synced_at, devices, ports, links, alerts, fdb, linked_assets, server_version, error}` |

**接入与令牌加密**：`base_url` 为 LibreNMS 服务根地址（`http://` 或 `https://`，不含路径与凭据，如 `http://10.100.20.51:8000`），适配器自动拼接 `/api/v1`（`Authorization: Bearer`）与 `/api/v0`（`X-Auth-Token`）；`sync_interval_sec` 范围 60–3600（默认 300）。令牌以 `ring` AES-256-GCM 加密保存于 `nms_integration_secrets.encrypted_token`，主密钥为 `<数据库目录>/nms.key`（32 字节、0600）；接口仅返回 `token_configured: true` 与 `token_masked: "••••••"`，任何接口都不回显明文。LibreNMS v0 设备响应中的明文 SNMP `community` 在解析层被忽略，不落库、不记日志、不返回前端。

**只读快照与资产关联**：数据库表为 `nms_integration_secrets`、`nms_devices`、`nms_interfaces`、`nms_links`、`nms_alerts`、`nms_fdb`；升级时检测到 v2.3.0 旧架构（`credential_id`/`deleted_at`）自动清理旧凭证/采样/告警表，重复启动不清空同步缓存。设备字段包含 `id, hostname, mgmt_ip, name, system_name, vendor, model, serial, sys_descr, sys_contact, sys_object_id, os, os_version, device_type, location, status, uptime_sec, last_polled_at, notes, disabled, ignored, asset_id, asset_code, asset_name, asset_match, ipam_notes, asset_override, synced_at, ports_down, ports_total, active_alerts`。自动关联按顺序：① `it_assets.serial_no` 与 `serial` 精确匹配；② 资产名称包含管理 IP 或系统名；③ 从 `ipam_addresses.notes` 补 IPAM 备注。端口项包含 `if_index, name, description, interface_type, is_physical, admin_status, oper_status, speed_bps, mac, vlan, in_bps, out_bps, in_perc, out_perc, in_errors_delta, out_errors_delta, last_polled_at`。告警项包含 `rule_id, rule_name, severity, state, message, timestamp, notes, detail_json, active, ack_note, ack_by, ack_at, device_name, device_ip`；链路项包含 `local_device_id, local_port_id, remote_device_id, remote_hostname, remote_port, protocol, active, local_device_name, remote_device_name, local_port_name, local_device_status`。

**终端接入定位、使用人关联与 FDB**：`/api/v0/resources/fdb` 返回 `ports_fdb`（`ports_fdb_id, port_id, mac_address, vlan, device_id, updated_at`），解析层归一化 MAC 为 12 位小写十六进制并过滤全零/非法地址，落库 `nms_fdb`；旧版 LibreNMS 无该端点时降级为空表，不影响其他同步。FDB 是纯快照，在同步事务内全量替换以避免数万条 id 触发 SQLite 参数上限。`access` 项包含 `fdb_id, mac, mac_formatted, client_id, hostname, ip_addresses, owner, owner_department, owner_email, owner_code, client_asset_code, owner_match, owner_confidence, owner_evidence, confidence, confidence_label, primary, evidence, last_seen, port{id, device_id, device_name, device_ip, device_asset_code, device_asset_name, name, description, oper_status, speed_bps, vlan, is_physical, mac_count, fdb_updated_at}`。

身份线索来自 `device_ip_bindings`（排除 `released`）与 `ipam_addresses.mac`，证据标签为「终端网卡绑定」「IPAM 地址台账」「LibreNMS FDB」等；端口置信度基础分 agent 95 / 人工 92 / ARP 84 / IPAM 90 / 仅 FDB 70，Down 端口 −15、非物理端口 −20、同 MAC 多端口命中 −5、端口学习 MAC 超过 50 个时按 `ceil(log2(mac_count/50))` 最多再 −20，区间 30–99（≥90「高」、≥70「中」、其余「低」）；同一 MAC 多端口时按 `(confidence, -mac_count)` 选最佳端口标记 `primary=true`，`primary_total` 为最佳匹配终端数，前端默认仅显示最佳匹配。

使用人关联独立于端口置信度：主路径为 `MAC → device_ip_bindings(client_id) → device_asset_links → it_assets.user_name`（优先 `confirmed`/`manual`，取值 98/94/90/82/70），其次 `ipam_addresses.mac → owner`，再次以终端 IP 桥接 `ipam_addresses.address → owner`，输出 `owner_match`（`人工确认|自动建议|IPAM 登记|历史关联|多使用人候选|未匹配`）、`owner_confidence` 与 `owner_evidence`。匹配不到时 `owner=""`、`owner_match="未匹配"`、`owner_confidence=0`；无 FDB 命中时 `total=0`、`items=[]`。定位结果只读，不写回终端绑定、IPAM 或资产台账。

**调度与维护**：调度器启动 15 秒后首次同步，之后按 `sync_interval_sec` 周期同步；同步失败保留上一次成功快照并在 `last_sync_error` 显示原因。本地 NMS 采样表已移除，每日维护不再处理 `FURNACE_NMS_METRICS_RETENTION_DAYS`。

前端深链：`#/nms?tab=overview|devices|alerts|links|access|settings`（`access` 支持 `&q=` 预设查询）、`#/nms/devices/<id>?tab=overview|interfaces|access|links|metrics|alerts`。

## 6. 令牌管理接口

创建：

```http
POST /api/admin/api-tokens
Authorization: Basic <管理员凭据>
Content-Type: application/json

{"name":"资产报表集成"}
```

返回示例：

```json
{"id": 12, "token": "furnace_<仅创建时显示的随机令牌>"}
```

列表只返回元数据，不返回令牌：`id`、`name`、`created_at`、`revoked_at`。撤销：`DELETE /api/admin/api-tokens/{id}`。

## 7. 状态码与边界

- `200`：读取或操作成功；个别创建请求返回成功 JSON
- `304`：支持 ETag 的资源未变化
- `400`：参数格式、业务状态或批次校验失败
- `401`：认证失败
- `404`：设备、快照或资源不存在
- `409`：状态冲突，例如无可重试任务
- `500`：服务端或依赖服务错误
- 管理 JSON 请求体上限为 64 KiB；上传路由请求体上限为 8 MiB
- 设备序列号、遥测与资产数据可能受客户端版本、操作系统权限、硬件驱动及采集支持范围影响；空值表示不可用/未提供，不应解释成数值 0

## 8. 与实现对应的源文件

- 路由、鉴权、OpenAPI：`crates/server/src/api.rs`
- 内置资产系统与 IP 管理：`crates/server/src/assets.rs`、`crates/server/src/assets/epandian.rs`、`crates/server/src/ipam.rs`
- 设备 / 资产 / IP 联动：`crates/server/src/linkage.rs`
- 网络管理（NMS，LibreNMS 集成）：`crates/server/src/nms.rs`（接入配置、令牌加密、只读同步、资产关联与接口）、`crates/server/src/nms/librenms.rs`（LibreNMS v1/v0 API 客户端与白名单解析）、`crates/server/src/nms/access.rs`（FDB、终端绑定、IPAM 与资产使用人融合定位）、`crates/server/src/nms/operations.rs`（统一告警、Down 端口降噪、资产对账与高利用率端口）
- 四大子系统总览：`crates/server/src/subsystems.rs`
- 请求/响应协议：`crates/protocol/src/lib.rs`
- 硬件和序列号结构：`crates/hwinfo/src/model.rs`、`crates/hwinfo/src/serial.rs`
- 错误响应：`crates/server/src/error.rs`
