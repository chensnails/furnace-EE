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

### 5.2 网络管理（NMS）接口

v2.3.0 起提供 `/api/admin/nms/*`，用于网络设备纳管、SNMP v2c 轮询、端口/指标查询与网络告警。所有接口需要管理员 Basic 认证，写操作写入管理审计日志。

| 方法 | 路径 | 用途 |
| --- | --- | --- |
| GET | `/nms/overview` | 总览：`devices{total,enabled,up,down,unknown}`、`interfaces{physical_total,physical_up,physical_down}`、`alerts{active,critical,warning,acknowledged}`、`last_poll_at`、`top_interfaces`、`recent_devices`、`recent_alerts`、`settings` |
| GET/POST | `/nms/credentials` | 凭证列表 / 创建凭证；创建 `{name, kind:"snmp_v2c", secret}`，重名返回 409 |
| PUT/DELETE | `/nms/credentials/{id}` | 更新名称/团体字（`secret` 可选，留空表示不修改）/ 删除（被设备引用返回 400） |
| POST | `/nms/credentials/{id}/test` | 用该凭证测试设备连通性；请求 `{host}`（IP、IP:端口或主机名），返回探测结果且不落库 |
| GET/POST | `/nms/devices` | 设备列表（查询 `q`、`status` 取 `up/down/unknown`、`type` 取六种设备类型）/ 新增设备 |
| POST | `/nms/devices/import` | 批量导入 `{lines, credential_id?, default_type?}`；`lines` 每行 `名称,管理IP[,类型[,位置]]`，最多 200 行，返回 `{created, skipped:[{line, reason}]}` |
| POST | `/nms/devices/probe` | 用表单中的地址与凭证探测系统信息（不落库）：`{host, credential_id}` |
| GET/PUT/DELETE | `/nms/devices/{id}` | 设备详情 / 更新字段 / 软删除（自动关闭该设备活动告警，历史采样保留） |
| POST | `/nms/devices/{id}/poll` | 立即轮询一次并落库，返回 `{ok, status, error, warning, latency_ms, interfaces, interfaces_up, active_alerts}` |
| POST | `/nms/devices/{id}/probe` | 用已保存的地址与凭证探测 SNMP 系统信息 |
| GET | `/nms/devices/{id}/interfaces` | 端口快照与计数 `{device_id, include_virtual, items, counts:{total, physical, physical_up, physical_down}}`；`include_virtual=1` 时包含虚拟接口 |
| GET | `/nms/devices/{id}/metrics` | 指标趋势：`range=1h|24h|7d`（默认 `24h`）、`if_index` 可选，返回 `interface_series` 与 `device_series` |
| GET | `/nms/alerts` | 网络告警列表：`status=active|resolved|all`（默认 `active`）、`severity=critical|warning`、`device_id`；返回 `{items, total, active}`，最多 300 条 |
| POST | `/nms/alerts/{id}/ack` | 确认告警；请求 `{note?}`（最多 200 字），只记录确认人与时间，不关闭告警 |
| GET/PUT | `/nms/settings` | 读取/保存轮询与告警设置：`{poll_interval_sec, offline_failures, utilization_threshold, utilization_sustain_sec, error_rate_threshold}` |

**凭证与加密**：`nms_credentials.encrypted_secret` 使用独立主密钥 `<数据库目录>/nms.key`（32 字节，首次启动生成、0600）做 AES-256-GCM 加密；接口响应只包含 `secret_configured: true`、`secret_masked: "••••••"` 与 `device_count`，任何接口都不返回明文团体字。当前仅支持 `snmp_v2c`。

**设备字段与探测结果**：新增/更新设备字段为 `name`、`mgmt_ip`（支持 `IP` 或 `IP:端口`，缺省 161）、`device_type`（`switch/router/firewall/ap/server/other`）、`vendor`、`model`、`serial`、`os_version`、`location`、`rack`、`credential_id`、`poll_interval_sec`（0 表示继承全局默认）、`enabled`、`notes`。更新时 `credential_id: 0` 表示解除凭证绑定。设备详情附 `effective_poll_interval_sec` 与端口/告警汇总。探测结果结构为 `{ok, latency_ms, error?, system:{descr, object_id, name, uptime_seconds, contact, location}, identification:{vendor, model, device_type}}`；厂商识别基于 `sysObjectID` 前缀（华为 `2011`、华三 `25506`、思科 `9`、锐捷 `4881`、中兴 `3902`、飞塔 `12356`、TP-Link `11863`、MikroTik `14988`、Aruba `14823`、HPE `11`、Dell `674`、Netgear `4526`、Juniper `2636`、Ubiquiti `41112`、Brocade `1588`、Net-SNMP `8072`）并结合 `sysDescr` 推断型号与类型。`mgmt_ip` 与未删除设备冲突返回 409。

**端口与指标**：`items` 每项包含 `if_index/if_name/if_descr/if_alias/if_type/admin_status/oper_status/speed_bps/mac_address/mtu/is_physical/last_change_at/in_bps/out_bps/utilization_percent/in_errors_delta/out_errors_delta/high_util_since/updated_at/last_poll_at`。轮询通过 IF-MIB `ifTable` + `ifXTable` 采集；`is_physical=false` 的接口（Loopback/VLANIF/Tunnel/Null 等）默认不返回且不参与端口告警。首次采集只建立计数器基线，后续按采样间隔差分计算 bps、利用率与错包增量；利用率分母为链路速率（`ifHighSpeed`/`ifSpeed`）。指标响应 `interface_series` 每项 `{at, in_bps, out_bps, in_errors, out_errors, samples}`：查询未指定 `if_index` 时按物理端口在同一次采样内求和，再取桶内平均（`in_errors/out_errors` 为桶内单次采样错包增量的最大值）；`device_series` 每项 `{at, cpu_percent, mem_percent, temperature_c, uptime_seconds}`，取桶内平均，设备不支持对应私有 MIB 时为 `null`。聚合桶：`1h` 为 60 秒、`24h` 为 300 秒、`7d` 为 1800 秒。

**告警口径**：告警项包含 `id, device_id, device_name, device_ip, kind, subject, severity, active, detail, first_seen_at, last_seen_at, resolved_at, ack_by, ack_at, ack_note`。`kind` 取值：`device_offline`（`subject=""`，`severity=critical`，`detail={error, failures, offline_threshold, last_success_at}`，连续失败达到阈值触发，一次成功即恢复）、`port_down`（`subject=if_index`，`detail={if_index, if_name, if_descr, status, last_change_at}`，仅上次 Up 本次非 Up 触发，恢复 Up 关闭）、`utilization_high`（`detail={if_index, if_name, utilization_percent, threshold, sustain_seconds, since, speed_bps, in_bps, out_bps}`，达到阈值并持续窗口后触发，回落后关闭）、`errors_high`（`detail={if_index, if_name, errors, in_errors, out_errors, packets, ratio_percent, threshold}`，错包占比达到阈值且错包 ≥ 10 或报文 ≥ 100 时触发）。活动告警按 `(device_id, kind, subject)` 唯一，重复触发只刷新 `last_seen_at` 与详情；恢复写 `resolved_at`，再次触发生成新记录（`detail` 为 JSON 对象）。

**设置校验**：`poll_interval_sec` 30–86400（默认 300）、`offline_failures` 1–20（默认 3）、`utilization_threshold` 1–100（默认 80）、`utilization_sustain_sec` 0–86400（默认 300）、`error_rate_threshold` 0.01–100（默认 1）。调度器启动 10 秒后首次扫描，此后每 15 秒挑选到期设备（并发上限 16）；指标采样由每日维护任务按 `FURNACE_NMS_METRICS_RETENTION_DAYS`（默认 30 天）清理。

前端深链：`#/nms?tab=overview|devices|alerts|credentials|settings`、`#/nms/devices/<id>?tab=overview|interfaces|metrics|alerts`。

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
- 网络管理（NMS）：`crates/server/src/nms.rs`、`crates/server/src/nms/snmp.rs`（SNMP v2c 与厂商识别）、`crates/server/src/nms/poll.rs`（轮询落库与告警判定）
- 四大子系统总览：`crates/server/src/subsystems.rs`
- 请求/响应协议：`crates/protocol/src/lib.rs`
- 硬件和序列号结构：`crates/hwinfo/src/model.rs`、`crates/hwinfo/src/serial.rs`
- 错误响应：`crates/server/src/error.rs`
