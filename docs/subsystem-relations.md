# 炉大师 Furnace 四大子系统关系与联动性产品文档

> 版本基线：Furnace `v2.6.1` · 文档日期：2026-12-25 · 线上快照：2026-12-25 08:48（GMT+8，`10.100.20.51:8787`）  
> 适用范围：产品规划、研发设计、接口对接与运维对账。本文所有关系均对应当前代码实现，不描述未落地的规划能力。

---

## 1. 结论摘要

Furnace 管理端承载**桌面运维系统、资产系统、IP 管理系统、网络管理系统**四大子系统。四者不是四个独立部署的应用，而是**同一 Rust 服务进程、同一 SQLite 数据库、同一套管理端鉴权**下的四个业务域：

1. **共享底座**：单进程 `furnace-server`、单库 `furnace-server.db`（WAL + 4 连接 RAII 池）、统一 Basic 管理会话 / Bearer 只读令牌、统一前端门户与全局搜索。
2. **两层联动**：
   - **关系联动层**（`crates/server/src/linkage.rs`）：`device_asset_links`、`device_ip_bindings`、`linkage_anomalies` 三张表，以「关系、证据、置信度、时间」为口径，打通**桌面运维 ↔ 资产 ↔ IPAM**。
   - **只读融合视图**（`crates/server/src/nms/access.rs`、`nms/operations.rs`）：直接跨表读取 LibreNMS 快照与前三系统主数据，提供**接入端口定位、使用人匹配、统一告警与运维对账**，不改写任何源数据。
3. **联动成熟度**：桌面运维—资产、桌面运维—IPAM 为**双向写关系 + 自动对账闭环**；资产—IPAM 为**经终端身份间接联动**；网络管理与前三系统为**只读单向融合 + 管理端人工确认写回网元关联字段**。LibreNMS 侧全程只读，不重复实现 SNMP 轮询、RRD 与告警规则。

---

## 2. 总体架构与分层

```mermaid
flowchart TB
  subgraph EXT["外部数据源（只读 / 采集）"]
    AG["Windows agnet<br/>快照 · 遥测 · 软件清单"]
    LN["LibreNMS 26.12.0<br/>SNMP · RRD · LLDP · FDB · 告警"]
    EP["易盘点 / 人员接口<br/>资产台账 · 使用人"]
    PROBE["IPAM 探测<br/>ARP / Ping / TCP"]
  end

  subgraph CORE["单一 furnace-server 进程 · 单一 SQLite · 统一鉴权"]
    subgraph MASTER["主数据层（四大子系统）"]
      D["桌面运维系统<br/>clients · snapshots · telemetry<br/>device_alerts · probe_tasks"]
      A["资产系统<br/>it_assets · it_asset_sync_runs"]
      I["IP 管理系统<br/>ipam_networks · ipam_addresses<br/>ipam_scan_tasks"]
      N["网络管理系统<br/>nms_devices · nms_interfaces<br/>nms_fdb · nms_links · nms_alerts"]
    end
    subgraph LINK["联动层"]
      L["linkage.rs 关系三表<br/>device_asset_links<br/>device_ip_bindings<br/>linkage_anomalies"]
      F["nms/access.rs + operations.rs<br/>只读融合查询（接入定位 / 统一告警 / 对账）"]
    end
  end

  subgraph UI["管理端统一门户（React + antd）"]
    SUB["子系统总览 #/subsystems"]
    P1["设备 / 告警 / 运维 #/devices …"]
    P2["资产台账 #/assets"]
    P3["IP 管理 #/ipam"]
    P4["网络管理 #/nms"]
    PX["联动异常 #/linkage · 顶栏全局搜索"]
  end

  AG -->|上报 / 轮询| D
  LN -->|周期只读同步 300s| N
  EP -->|周期同步| A
  PROBE -->|扫描结果| I

  D <-->|设备↔资产关系| L
  A <-->|资产存在与序列号| L
  D <-->|地址观测与绑定| L
  I <-->|台账 MAC / owner| L

  N -->|FDB · LLDP · 网元资产| F
  A -->|使用人 · 资产编码| F
  I -->|MAC / owner / notes| F
  D -->|终端 MAC / 告警| F
  L -->|关系证据| F

  CORE --> UI
```

**关键设计约束**

- 各子系统主数据各自维护，联动层只保存「关系 + 证据 + 置信度 + 时间」，不复制主数据。
- 外部系统（LibreNMS、易盘点）只读，所有写操作仅落在 Furnace 本地库并记录 `admin_audit_log`。
- 报表与定位查询结果优雅降级：缺少 FDB、未配置易盘点凭据、旧版 LibreNMS 无 FDB 端点时不影响其余子系统。

---

## 3. 四大子系统定义与职责边界

| 子系统         | key / 入口                    | 主数据表                                                                                                                                  | 数据来源                                          | 核心能力                                                | 总览指标口径（`GET /api/admin/subsystems`）                                                                       |
| ----------- | --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------- | --------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| **桌面运维系统**  | `desktop_ops` · `#/devices` | `clients`、`snapshots`、`telemetry`、`telemetry_latest`、`device_alerts`、`alert_acknowledgements`、`probe_keys`、`probe_tasks`、`identity_*` | Windows agnet 上报、服务器监测任务                      | 设备台账、硬件快照、遥测、告警与确认、运维任务、身份归并、采集密钥与节点                | 纳管设备（`clients.deleted_at IS NULL`）、活动告警（`device_alerts.active=1`）、联动异常（`linkage_anomalies.status='open'`） |
| **资产系统**    | `assets` · `#/assets`       | `it_assets`、`it_asset_sync_runs`、`it_asset_person_cache`、`it_asset_settings`                                                          | 易盘点 API + 人员查询接口                              | 资产台账同步、资产大屏、多条件查询、同步计划、接口令牌、使用人解析                   | 资产总数、`sync_presence='present'` 当前批次、缺失待核对、已匹配设备（去重 `device_asset_links` 主机级关系）                            |
| **IP 管理系统** | `ipam` · `#/ipam`           | `ipam_networks`、`ipam_addresses`、`ipam_scan_tasks`、`ipam_scan_schedules`、`ipam_thresholds`                                            | 网段规划 + ARP/Ping/TCP 主动探测 + 台账导入               | 网段与地址台账、分配回收、重叠检测、容量阈值告警、导入导出                       | 网段数、地址数、已占用（`status NOT IN ('available','free')`）                                                         |
| **网络管理系统**  | `nms` · `#/nms`             | `nms_devices`、`nms_interfaces`、`nms_fdb`、`nms_links`、`nms_alerts`、`nms_integration_secrets`                                           | LibreNMS v1 `/api/v1/*` + v0 `/api/v0/*` 只读同步 | 网元/端口/LLDP/FDB/告警同步、网元资产关联、接入端口定位、统一告警与运维对账、实时端口利用率 | 纳管网元、在线设备、物理口 Down 总数、活动网络告警                                                                              |

> 说明：资产系统未配置易盘点凭据时状态为「未配置」，保留本地台账只读展示；其余三系统均为 `active`。

---

## 4. 子系统之间的关系总览

### 4.1 4 × 4 联动矩阵

行 = 发起/数据来源，列 = 受影响/被引用方；「—」表示无直接联动。

| 行 ↓ \ 列 →   | 桌面运维系统                                                           | 资产系统                                                                                                                   | IP 管理系统                                                                                            | 网络管理系统                                                                                                                   |
| ----------- | ---------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| **桌面运维系统**  | —                                                                | **双向写关系**：序列号/部件自动建议 + 人工确认；`device_asset_links`；异常 `asset_missing_online` / `serial_mismatch` / `asset_user_mismatch` | **双向写关系**：上报与遥测写 `device_ip_bindings`；IP 冲突 / 共享 MAC 异常；设备详情展示 IP 台账；IP 地址清单反跳设备                   | **只读融合**：终端告警并入 `unified-alerts`；设备详情调用 `/nms/devices/{id}/access` 反查端口下终端；IP 地址清单跳 `#/nms?tab=access&q=<IP>`            |
| **资产系统**    | 由 `reconcile` 投影关联状态（缺失→`stale`，恢复→原状态）；提供使用人与资产编码               | —                                                                                                                      | **间接联动**：经终端↔资产关联提供 `user_name`；`it_assets.raw_json` 与 `ipv4_mac` 交叉验证补录 IPAM `mac + owner`；无直接写接口 | **网元资产匹配**：`auto_link_assets` 按序列号 > 管理 IP > 系统名三级匹配，写 `nms_devices.asset_*`；人工 `asset_override`；`operations` 输出未关联与台账差异 |
| **IP 管理系统** | 地址台账 `mac/owner/notes` 参与地址绑定与冲突判定；扫描完成后触发 `reconcile`；定位按钮跳接入端口 | 台账 owner/资产编码作为使用人证据来源；与资产使用人差异参与异常判定                                                                                  | —                                                                                                  | **只读融合 + 投影**：`ipam_addresses.notes` 投影到 `nms_devices.ipam_notes`；FDB + IPAM MAC/owner 融合定位接入端口；定位结果不回写台账                |
| **网络管理系统**  | 统一告警合并 `nms_alerts` 与 `device_alerts`；本地确认互不修改对方历史               | 读 `it_assets` 使用人、资产编码与序列号；`operations` 输出资产对账                                                                         | 读 `ipam_addresses` 的 MAC/owner/notes；不改动 IPAM 台账                                                   | —                                                                                                                        |

### 4.2 子系统关系图

```mermaid
graph LR
  D["桌面运维系统<br/>设备 · 告警 · 遥测"]
  A["资产系统<br/>台账 · 使用人"]
  I["IP 管理系统<br/>网段 · 地址 · 探测"]
  N["网络管理系统<br/>LibreNMS 只读快照"]
  L[("联动层 linkage.rs<br/>关系三表 + 300s 对账")]
  F[("只读融合视图<br/>接入定位 / 统一告警 / 对账")]

  D <-->|"序列号/部件关联<br/>地址观测"| L
  A <-->|"存在状态/使用人<br/>资产编码"| L
  I <-->|"MAC/owner/notes<br/>冲突判定"| L
  D -.->|"告警合并"| F
  A -.->|"使用人"| F
  I -.->|"MAC/notes"| F
  N -.->|"FDB/LLDP/网元"| F
  L -.->|"关系证据"| F
  A -->|"网元↔资产匹配<br/>asset_override"| N
  I -->|"notes 投影"| N
  F -.->|"只读展示与深链"| D
  F -.->|"只读展示与深链"| I
```

图例：实线双向 = 写入关系表并参与自动对账；实线单向 = 有明确字段写回；虚线 = 只读融合或前端跳转。

---

## 5. 六条两两关系逐条说明

### 5.1 桌面运维 ↔ 资产系统（双向写关系，闭环对账）

|   |   |
| - | - |

- **关联主键**：`client_id` ↔ `epandian_id`；部件级另带 `scope='host'|'component'`、`part_kind`、`serial_norm`。
- **匹配方式**：按规范化序列号（`canonical_asset_serial`）自动建议（`source='auto'`，`state='suggested'`），管理员在设备详情「联动」页或资产详情人工确认（`source='manual'`，`state='confirmed'`）；旧 `/assets/components/confirm|unlink` 投影到新表。
- **对账动作**：资产同步结束触发 `reconcile`——资产 `sync_presence='missing'` 时关联置 `stale`，批次恢复时回到 `confirmed`（人工）或 `suggested`（自动），并刷新 `asset_code`；遥测/快照上报只写地址观测，不触发全量对账。
- **解除语义**：解除人工关联时同步清空 `clients.asset_code_override` / `user_name_override` 与旧表 `client_assets` 的对应回显，且返回 `auto_reattach=false`；解除自动建议时返回 `auto_reattach=true`，后续对账若唯一序列号仍匹配会重新生成建议（前端以「解除建议」与「解除关联」区分）。
- **异常类型**：`asset_missing_online`（资产缺失但设备 120 秒内在线）、`serial_mismatch`、`asset_user_mismatch`。
- **生命周期**：设备软删除/合并/硬删经 `on_client_deleted`、`on_identity_merge`/`undo` 释放或迁移手工关联，标记 `merged_from`，避免幽灵关系。

### 5.2 桌面运维 ↔ IP 管理系统（双向写关系，冲突治理）

|   |   |   |   |
| - | - | - | - |

- **写入路径**：`db::upload` 与 `db::ingest_telemetry` 调用 `record_address_observation` / `record_telemetry_observations` 写入 `device_ip_bindings`（来源 `agent` / `arp` / `manual`，状态 `active|stale|conflict|released`）；IPAM 扫描结束调用 `reconcile`，`ipam_addresses` 的 `mac`、`owner`、`notes` 参与地址绑定与冲突判定。
- **冲突口径**：`ip_conflict` 为同 IP 被多台非虚拟设备同时观测；`shared_mac` 为同一物理 MAC 在 2 小时窗口内出现在多台设备；**虚拟/隧道网卡不参与 IP 冲突判定**（`is_virtual_interface` 同时校验网卡名关键字与 MAC 厂商前缀，避免把重命名的「以太网 2/3」虚拟网卡或真实 USB 网卡误判）。
- **TTL 与终态**：地址绑定超过 `IP_BINDING_TTL_DAYS = 7` 天未再观测标记 `stale` 并保留历史；`released` 为人工终态，`upsert_agent_binding` 不会因设备继续上报而重新激活，需手工重新绑定。虚拟/隧道网卡绑定在人工重绑（未传 MAC）时沿用既有 `mac` 与 `virtual` 属性，不降级为物理网卡。
- **界面互跳**：设备详情展示 IP 台账与地址绑定；IP 地址清单提供设备使用人、在线状态、证据来源与「查看接入端口」定位按钮。

### 5.3 资产系统 ↔ IP 管理系统（经终端身份间接联动）

- 两者**没有直接写接口**，通过「终端 ↔ 资产」与「终端/IPAM ↔ MAC」形成闭环：
  - `it_assets.user_name` 与 `it_assets.raw_json` 中的自定义 MAC/资产编码，经 LibreNMS `ipv4_mac` 与 IPAM 台账交叉验证后补录 `ipam_addresses.mac + owner + notes`；
  - IPAM 中登记的 `owner` 反哺接入定位的「使用人」匹配（在 `access.rs` 中与资产使用人共同构成证据链）。
- **用途**：解决「只有 IP、没有 agnet 上报」的终端使用人归属问题，提升接入定位覆盖率。

### 5.4 桌面运维 ↔ 网络管理系统（只读融合，告警与端口双向可见）

|   |   |   |
| - | - | - |

- **统一告警**：`GET /api/admin/nms/unified-alerts` 合并 `nms_alerts`（网络侧）与 `device_alerts + alert_acknowledgements`（终端侧），统一输出 `source=network|client`、`target`、`severity`、`status=pending|acknowledged` 与分组计数；两类确认入口 `/nms/alerts/{id}/ack` 与 `/api/admin/alerts/{client_id}/{kind}/ack` **各自独立**，仅记录本地知悉状态，不修改 LibreNMS 或终端告警历史。
- **端口反查终端**：`GET /api/admin/nms/devices/{id}/access` 从交换机端口下学习到的 MAC 反查终端、IP 与使用人。
- **前端跳转**：IP 地址清单定位按钮 → `#/nms?tab=access&q=<IP>`；`AccessTab` 同步深链 `q`。

### 5.5 资产系统 ↔ 网络管理系统（网元资产匹配 + 人工覆盖）

- **自动匹配**：每次 LibreNMS 同步后 `auto_link_assets` 对 `asset_override=0` 的网元按三级优先级匹配 `it_assets`：
  1. 序列号精确匹配（`serial_no` ≥ 4 字符，大写规范化）→ `asset_match='serial'`；
  2. 管理 IP 包含于资产名称 → `asset_match='ip'`；
  3. 系统名包含于资产名称 → `asset_match='system_name'`。  
     匹配结果写入 `nms_devices.asset_id / asset_code / asset_name / asset_match`。
- **人工例外**：`PUT /nms/devices/{id}/asset` 关联/解除时置 `asset_override=1`，后续同步不再覆盖；适用于 UPS 适配器等台账无对应资产的非网络设备。
- **对账输出**：`GET /api/admin/nms/operations` 给出未关联资产明细（标注序列号缺失、疑似非网络设备与候选资产）及人工覆盖、重复关联、序列号不一致汇总。

### 5.6 IP 管理系统 ↔ 网络管理系统（只读融合 + 备注投影）

- **备注投影**：`auto_link_assets` 读取 `ipam_addresses.notes`（按 `mgmt_ip` 精确匹配）写入 `nms_devices.ipam_notes`，让网元详情直接显示机房/位置备注。
- **接入端口定位**：`GET /api/admin/nms/access` 融合 `nms_fdb`（端口 MAC 学习表）+ `device_ip_bindings` + `ipam_addresses` + `device_asset_links` + `it_assets`，回答「某 IP / MAC / 主机名 / 使用人接在哪个交换机端口、归谁使用」，输出证据链、端口置信度与使用人置信度。
- **只读边界**：定位结果不写回终端绑定或 IPAM 台账；多端口命中自动降低置信度并并列展示，默认仅标记最佳端口（`primary`）。

---

## 6. 端到端联动场景

### 场景 A：从 IP 地址定位接入交换机端口与使用人（跨四系统）

```mermaid
sequenceDiagram
  participant U as 管理员
  participant UI as IP 地址清单
  participant ACC as /nms/access（只读融合）
  participant DB as 单一 SQLite
  U->>UI: 点击 10.100.137.46 旁「查看接入端口」
  UI->>UI: 跳转 #/nms?tab=access&q=10.100.137.46
  UI->>ACC: GET /api/admin/nms/access?q=10.100.137.46
  ACC->>DB: 1. ipam_addresses 查 mac / owner / notes
  ACC->>DB: 2. device_ip_bindings + clients 查主机名/设备身份
  ACC->>DB: 3. device_asset_links + it_assets 取使用人（人工确认 > 自动建议 > 历史）
  ACC->>DB: 4. 按归一化 MAC 精确查 nms_fdb（idx_nms_fdb_mac）
  ACC->>DB: 5. 关联 nms_devices / nms_interfaces 得交换机与端口
  ACC-->>UI: 端口 + VLAN + 使用人 + 证据链 + 置信度
```

**匹配不到或多候选的输出口径**

- 匹配不到：返回空结果并显示「未识别终端 / 未匹配」，提示补全终端绑定、IPAM MAC/owner 或人工确认终端↔资产关联；FDB 未学习到时需等待 LibreNMS 轮询或立即同步。
- 多端口：并列展示所有命中端口，按 `mac_count` 惩罚（高扇出级联口降权）、端口状态与 LLDP 链路计算置信度，仅一个端口标记 `primary`。
- 人员多来源：按「人工确认 > 自动建议 > 历史」择优，输出 `owner_match` 与 `owner_confidence`。

### 场景 B：统一告警与运维清单（网络 + 终端）

`GET /api/admin/nms/unified-alerts` 合并两类告警；`GET /api/admin/nms/operations` 将物理 Down 口按「活动 LLDP 链路中断 / 曾有 FDB 学习 / 空闲预留」三级降噪，默认仅输出需关注项（`include_idle=1` 展开全部），同时输出未关联资产与台账差异；`GET /api/admin/nms/high-utilization` 按需从 LibreNMS 读取上联口与高扇出端口实时利用率 TopN（60 秒缓存），避免全量轮询 3420 个端口。


### 场景 C：异常治理闭环

|  |  |  |  |
| --- | --- | --- | --- |
`reconcile` 产出 `linkage_anomalies`（`open|resolved|ignored`），管理端 `#/linkage` 按主体提供深链：`#/devices/<id>?tab=linkage`、`#/assets?tab=query&asset_id=<id>`、`#/ipam?tab=addresses&search=<address>`；支持 `POST /linkage/anomalies/{id}/ignore|reopen` 与 `POST /linkage/reconcile` 手工触发。

---

## 7. 联动触发机制与关键口径

| 触发时机 | 调用入口 | 作用范围 |
|---|---|---|
| 资产同步完成 | `assets.rs` → `linkage::reconcile` | 资产存在状态投影、关联建议/异常重算 |
| IPAM 扫描完成 | `ipam/scan.rs` → `linkage::reconcile` | 地址绑定过期/冲突、异常重算 |
| 终端快照与遥测上报 | `db.rs` → `record_address_observation` / `record_telemetry_observations` | 实时写入地址观测，**不触发全量对账** |
| 身份合并 / 撤销 | `db.rs` → `on_identity_merge` / `on_identity_undo` + `reconcile` | 事务内迁移手工关联与手工绑定 |
| 设备删除 / 硬删除 | `db.rs` → `on_client_deleted` / `reject_deleted_client` | 释放关系与绑定；已删除设备上报错 410 |
| 定时对账 | `linkage::start_scheduler`，每 **300 秒** | 全量 `reconcile` |
| LibreNMS 同步 | `nms.rs` → `sync_now` / 调度（默认 **300 秒**，可配 60–3600） | 全量替换快照 + `auto_link_assets` |
| 人工操作 | `POST /linkage/reconcile`、`/linkage/device-asset`、`/linkage/device-address` | 即时对账 / 人工确认或解除 |

**统一标识口径**
- MAC 一律归一化：`lower(replace(replace(mac,':',''),'-',''))`，并在 `device_ip_bindings`、`ipam_addresses` 建表达式索引。
- 地址绑定来源置信度基准：`agent` 95、`manual` 92、`arp` 84、其他 80（与上报 `confidence` 取 `min(max(source,60), reported)`）。
- 在线判定：最近上报 ≤ 120 秒；绑定过期 TTL 7 天；物理 MAC 冲突窗口 2 小时。
- 虚拟网卡：`is_virtual_interface` 同时看网卡名关键字与 MAC 厂商前缀，只入库展示「虚拟网卡」Tag，不参与 IP 冲突判定。

---

## 8. 产品界面与深链规范

### 8.1 导航与统一入口

- 侧栏按四大子系统分组：桌面运维系统（设备/告警/运维/节点/身份/接口）、资产系统（资产台账）、IP 管理系统（IP 管理）、网络管理系统（网络管理）；「子系统总览」与「联动异常」为跨系统页面。
- 顶栏全局搜索（`GET /api/admin/search`）一次检索设备、资产与 IP 三类结果，分别跳转到对应子系统详情。
- 「子系统总览」`#/subsystems` 展示四张卡片的关键指标、状态、能力与入口（60 秒轮询）。

### 8.2 深链参数表（改造 UI 时须保留）

| 目标 | 深链格式 | 触发来源 |
|---|---|---|
| 设备联动页 | `#/devices/<id>?tab=linkage` | 联动异常、全局搜索、资产详情 |
| 资产查询页 | `#/assets?tab=query&asset_id=<epandian_id>` | 联动异常、设备详情、全局搜索 |
| IP 地址清单 | `#/ipam?tab=addresses&search=<address>` | 联动异常、设备详情、全局搜索 |
| 接入端口定位 | `#/nms?tab=access&q=<IP/MAC/主机名/使用人>` | IP 地址清单定位按钮、设备详情「当前 IP」列表 |
| 运维对账 | `#/nms?tab=reconcile` | 网络管理系统内部 |
| 联动异常总览 | `#/linkage` | 侧栏跨系统入口 |

共享枚举与文案集中在 `crates/server/web/src/lib/linkage.ts`。

---

## 9. 线上联动现状基线（2026-12-25 08:48）

| 子系统 | 指标 | 数值 |
|---|---|---|
| 桌面运维 | 纳管设备 / 活动告警 / 联动异常 | 36 / 32 / 3 |
| 资产系统 | 资产总数 / 当前批次 / 缺失待核对 / 已匹配终端 | 2046 / 2038 / 8 / 25 |
| IP 管理 | 网段数 / 地址数 / 已占用 | 9 / 8686 / 391 |
| 网络管理 | 纳管网元 / 在线 / 物理口 Down 原始数 / 关联资产网元 | 64 / 64 / 1765 / 53 |
| 接入定位 | FDB 条目 / 去重 MAC / 活跃端口 | 32068 / 3259 / 983 |
| 接入定位 | 已知终端 MAC / 终端 MAC 总数 / 覆盖率 | 48 / 70 / 68.6% |
| 接入定位 | 匹配到使用人的 FDB MAC | 34 |
| 统一告警 | 总数（终端 / 网络）/ 待确认 | 26（26 / 0）/ 26 |
| 联动异常 | 3 条 | 2 × `ip_conflict`、1 × `shared_mac` |

> 口径提示：「已匹配终端 25」统计桌面运维侧 `device_asset_links` 主机级关系；「关联资产网元 53」统计 `nms_devices` 已匹配 `it_assets` 的网络设备，两者对象不同，不可直接相减。

---

## 10. 联动性评估与产品边界

### 10.1 成熟度分级

| 关系 | 级别 | 说明 |
|---|---|---|
| 桌面运维 ↔ 资产 | **L3 闭环** | 自动建议 + 人工确认 + 对账 + 异常恢复 + 生命周期迁移 |
| 桌面运维 ↔ IPAM | **L3 闭环** | 上报实时写绑定 + 扫描对账 + 冲突/虚拟网卡治理 |
| 资产 ↔ NMS | **L2 自动 + 人工覆盖** | 三级自动匹配 + `asset_override` 例外 + 台账差异清单 |
| IPAM ↔ NMS | **L2 只读融合** | notes 投影 + FDB/使用人融合定位；不回写台账 |
| 桌面运维 ↔ NMS | **L2 只读融合** | 统一告警 + 端口反查终端；确认态各自独立 |
| 资产 ↔ IPAM | **L1 间接联动** | 通过终端身份与使用人证据串联，无直接写接口 |

### 10.2 明确边界（不做的事）

- **不做拓扑可视化**：按现场决策取消原 v2.6.1 分层 SVG 拓扑方案；Furnace 仅以「链路」标签与 `GET /api/admin/nms/links` 提供 LLDP 链路数据，拓扑视图直接使用 LibreNMS 自带页面。
- **不重复建设网管采集**：SNMP 轮询、RRD 趋势、LLDP 发现、告警规则与通知全部以 LibreNMS 为准，Furnace 只读同步。
- **不自动反向写外部系统**：接入定位不写回终端绑定或 IPAM；告警确认不改 LibreNMS；网元资产人工确认只写本地 `nms_devices.asset_override`。
- **不把 FDB 全量 ARP MAC 导入 IPAM**：以免终端 MAC 分母被网络设备 MAC 撑大而失真；仅按资产台账与终端绑定交叉验证后补录。

### 10.3 当前局限与演进建议

1. **接入定位覆盖率 68.6%**：22 个终端 MAC 尚未在 FDB 中形成已知匹配；优先补全 14 个 FDB 已知但资产台账无使用人的 agent 终端 MAC，以及 IPAM 中缺失的 `owner`。
2. **FDB 时效**：依赖 LibreNMS 轮询周期，终端刚接入时可能尚未学习到；界面已展示 FDB 与同步时间，可手工触发 `/nms/sync`。
3. **离线终端旧版 agnet**：15 台离线终端仍可能运行 2.0.6 等旧版，地址观测与软件清单完整度受限；服务端缓存版本以 `manifest.json` / `/api/probe/asset/metadata` 为准（当前 2.6.0），需按管理端安装命令逐台升级。
4. **令牌与密钥安全**：LibreNMS API 令牌用数据卷 `nms.key`（AES-256-GCM）加密保存，备份数据库时必须一并备份 `nms.key`；令牌泄露后应在 LibreNMS 侧轮换并重新录入。
5. **性能约束**：联动查询禁止写回不可索引的「MAC 相关子查询 + `lower(replace(replace(...)))`」全表统计口径（v2.5.2 曾造成 8.8 秒全站阻塞）；保持 WAL 连接池、归一化 MAC 表达式索引、30 秒接入摘要缓存与按需 FDB 查询。
6. **后续候选项**（均已脱离拓扑方向）：告警通知与协同、配置备份（Oxidized/Rancid 评估）、运维增强。

---

## 11. 关联代码与接口索引

| 领域 | 后端文件 | 主要接口 |
|---|---|---|
| 总览 | `crates/server/src/subsystems.rs` | `GET /api/admin/subsystems` |
| 设备↔资产↔IP 联动 | `crates/server/src/linkage.rs` | `/api/admin/entities/device/{client_id}`、`/entities/asset/{epandian_id}`、`/search`、`/linkage/reconcile`、`/linkage/anomalies`、`/linkage/anomalies/{id}/ignore|reopen`、`/linkage/device-asset`、`/linkage/device-address` |
| 资产系统 | `crates/server/src/assets.rs`、`assets/epandian.rs` | `/api/admin/it-assets/*`、`/api/v1/it-assets/*` |
| IP 管理 | `crates/server/src/ipam.rs`、`ipam/scan.rs`、`ipam/cidr.rs` | `/api/admin/ipam/*` |
| 网络管理 | `crates/server/src/nms.rs`、`nms/librenms.rs`、`nms/access.rs`、`nms/operations.rs` | `/api/admin/nms/*` |
| 前端联动口径 | `crates/server/web/src/lib/linkage.ts`、`components/GlobalSearch.tsx`、`pages/SubsystemsPage.tsx`、`pages/LinkagePage.tsx` | 深链与状态枚举 |

---

## 12. 数据关联逻辑与交互逻辑对齐（v2.6.1 补丁）

### 12.1 三类关联与状态机

| 关系表 | 状态集合 | 合法流转 | 终态与恢复条件 |
|---|---|---|---|
| `device_asset_links` | `suggested` / `confirmed` / `stale` / `released` | 序列号唯一精确匹配 → `suggested`；人工确认 → `confirmed`；资产批次缺失 → `stale`；批次恢复 → 按 `source` 回到 `confirmed` 或 `suggested`；人工解除 → `released` | `released` 后若曾为人工确认，对账不重新建议；若曾为自动建议且序列号仍唯一匹配，对账重新生成 `suggested`（响应 `auto_reattach=true`） |
| `device_ip_bindings` | `active` / `stale` / `conflict` / `released` | 上报/扫描观测 → `active`；7 天未观测或 MAC 跨设备接管超时 → `stale`；同 IP 多物理设备 → `conflict` 异常；人工解除 → `released` | `released` 为人工终态，`upsert_agent_binding` 不因设备继续上报自动激活；人工绑定可重新置 `active` |
| `linkage_anomalies` | `open` / `ignored` / `resolved` | 检出 → `open`；人工忽略 → `ignored`；人工恢复检查 → `open`；对账未再检出 → `resolved` | `resolved` 是自动对账的历史终态，**禁止**再忽略或重新打开；`ignored` 在对账中保持忽略且仍刷新 `detail_json` 与 `last_seen` |

地址绑定来源置信度：`agent` 95、`manual` 92、`arp` 84，与上报 `confidence` 取 `min(max(source,60), reported)`；人工绑定写入 `source='manual'`、`confidence=100`。虚拟/隧道网卡（`is_virtual_interface` 同时看名称关键字与 MAC 厂商前缀）照常入库并展示「虚拟网卡」标签，但不参与 `ip_conflict` 与 `shared_mac` 判定。

### 12.2 本次排查出的问题点及修复

| # | 问题点 | 根因与影响 | 修复 | 验证 |
|---|---|---|---|---|
| 1 | 已恢复异常出现「忽略 / 重新检查」按钮 | 后端 `set_anomaly_status_sync` 未校验当前状态，可对 `resolved` 记录执行 ignore/reopen，把历史终态翻回 `open`，下一轮对账又 `resolved`，前端闪现；`LinkagePage` 对 `status !== 'ignored'` 一律显示「忽略」 | 后端限定 `open↔ignored`，对 `resolved` 返回 409「该异常已自动恢复，无需忽略或重新打开」，同态请求幂等；前端仅 `open` 显示「忽略」、`ignored` 显示「恢复检查」，`resolved` 仅保留「查看对象」 | 单测 `已恢复异常禁止忽略或重新打开且列表总数不受截断`；前端用例 `已恢复异常不提供忽略或重新检查` |
| 2 | 异常列表 `total` 是截断后条数 | `anomaly_list_value` 用 `items.len()` 作为 `total`，`limit=500` 截断时前端误以为总数只有 500 | 改为按同条件 `SELECT count(*)` 返回真实 `total`，并增加 `limit`、`truncated`；前端展示「共 N 条（仅显示前 M 条）」 | 同上后端单测；前端用例同上 |
| 3 | 人工重绑地址会把虚拟网卡降级为物理网卡 | `bind_address_sync` 未传 MAC 时把 `virtual` 写为 0，导致原虚拟绑定参与冲突判定，产生假 `ip_conflict` / `shared_mac`；前置冲突查询只看对方 `virtual=0`、不看本设备，口径与 `check_address_conflict` 不一致 | 未传 MAC 时沿用既有 `mac` 与 `virtual`；前置占用校验与 `check_address_conflict` 同口径（本设备虚拟则跳过）；绑定、冲突检测、审计纳入同一事务 | 单测 `人工重绑地址保留虚拟网卡标记且不产生假冲突` |
| 4 | 解除人工主机关联后旧编码/使用人回显 | `release_link_sync` 仅在 `it_assets.asset_code` 非空且 `asset_code_override` 相等时清空，资产无编码不清空；旧表 `client_assets` 未清理，仍是 `device_entity_value` / 全局搜索的兜底来源，与前端「已清空」提示矛盾 | 空编码时也清空 override；同步清理 `client_assets` 中匹配的 `asset_code`/`user_name`；响应返回 `auto_reattach` | 单测 `解除人工主机关联同步清理旧表回显`、`解除自动建议关联后对账仍按序列号重新建议` |
| 5 | 自动建议关联无法在前端解除 | 后端支持 `DELETE /linkage/device-asset` 解除自动建议，但 `LinkageView` 对 `state='suggested'` 只渲染「确认关联」 | 所有非已释放主机关联均提供解除入口，按 `source` 显示「解除建议」/「解除关联」，并按 `auto_reattach` 输出不同反馈文案 | 前端用例 `解除自动建议关联提示下次对账可能重新建议` |
| 6 | 候选资产占用只能提交后报错 | `host_candidates` 未返回关联摘要，前端无法预判定；手动弹窗虽有占用警告但「关联资产」按钮仍可点击 | `host_candidates` 复用 `asset_links_for` 注入 `linkage`；`lib/linkage.ts` 新增 `assetOccupiedBy` 统一 409 判定口径；候选列表与弹窗均显示占用提示并禁用提交按钮 | 前端用例 `候选资产已被其他设备人工确认占用时禁用确认并提示` |
| 7 | 后端地址绑定接口前端无入口 | `/linkage/device-address` POST/DELETE 已实现，设备详情「当前 IP」仅展示，缺少绑定/解除交互与接入端口跳转 | 当前 IP 行增加「查看接入端口」深链与「解除绑定」，卡片头部增加「绑定地址」弹窗；提示「已解除的绑定不会被设备上报自动恢复」与后端 `upsert_agent_binding` 一致 | 前端用例 `当前 IP 支持接入端口跳转、解除绑定与手工绑定` |
| 8 | IPAM 关联设备列未展示绑定状态 | 后端 `address_links` 返回 `state`，前端只展示设备/在线/来源/时间，`stale`/`conflict` 不可见 | 复用 `linkStateMeta` 在非 `active` 时展示状态标签 | 前端 `pnpm verify` 全绿 |

### 12.3 交互流程与后端行为对齐表

| 前端入口 | 接口与状态结果 | 边界处理与错误提示 |
|---|---|---|
| 设备详情「确认关联 / 确认为主机资产」 | `POST /linkage/device-asset` → `confirmed`，同步 `clients` override 与旧 `component_asset_links` | 资产已被其他设备人工确认 → 409「资产已人工关联设备「X」，请先解除原关联后再关联」，前端提前禁用并显示占用警告；设备/资产不存在 → 404 |
| 设备详情「解除建议 / 解除关联」 | `DELETE /linkage/device-asset` → `released`，清空 override 与 `client_assets` 回显，返回 `auto_reattach` | `auto_reattach=true` 提示下次对账可能重新建议；无活跃关联 → 404「关联」 |
| 设备详情「绑定地址」 | `POST /linkage/device-address` → `active` + `source=manual` | IP 解析失败 → 400「IP 地址无效」；同地址已被其他物理设备占用 → 409「该地址已绑定到设备 X，请先解除原绑定」；虚拟网卡绑定跳过占用拒绝且不产生冲突异常 |
| 设备详情「解除绑定」 | `DELETE /linkage/device-address` → `released` | 提示设备继续上报也不会自动恢复；无绑定 → 404「地址绑定」 |
| 设备详情「当前 IP → 查看接入端口」 | `#/nms?tab=access&q=<IP>` → `/api/admin/nms/access` | 与 IPAM 清单定位按钮共用同一深链口径；FDB 未学习到时展示「未识别终端/未匹配」 |
| 联动异常「忽略 / 恢复检查」 | `POST /linkage/anomalies/{id}/ignore\|reopen` → `ignored`/`open` | 记录不存在 → 404；`resolved` → 409；并发状态变化 → 409「异常状态已变化，请刷新后重试」；前端对 `resolved` 不提供操作按钮 |
| 「重新对账」 | `POST /linkage/reconcile` | 按钮期间禁用防并发；对账返回 `{links, bindings, anomalies}` 并刷新当前视图 |

### 12.4 回归验证要点

1. **后端单测**：`cargo test -p furnace-server --locked` 全绿（123 passed），重点覆盖 `linkage::tests` 中 4 个新增用例（异常终态与截断总数、虚拟网卡人工重绑、解除人工关联回显清理、解除自动建议再对账），并保留原有冲突占用、身份合并与软删除用例。
2. **全工作区**：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`。
3. **前端**：`pnpm verify`（lint / typecheck / 18 个测试文件 77 用例 / JS ≤ 500 KB、CSS ≤ 60 KB）与 `pnpm test:e2e`（smoke、axe）。
4. **端到端人工验收**：
   - 在设备详情对自动建议点「解除建议」→ 提示重新建议 → 点「重新对账」→ 建议重新出现；人工确认后点「解除关联」→ 设备头部资产编码与使用人清空、刷新后不复现。
   - 在被其他设备人工占用的资产上，候选列表与手动弹窗均显示占用提示且按钮禁用；绕过前端直接调用接口返回 409。
   - 对虚拟网卡绑定手工重绑（不传 MAC）→ 列表仍显示「虚拟网卡」标签、下一次对账不产生 `ip_conflict`。
   - 手工绑定/解除地址后，检查设备上报一轮遥测不会把 `released` 绑定重新激活。
   - 在联动异常页切换「已恢复」→ 无「忽略/重新检查」按钮；构造 >500 条记录时展示真实总数与截断提示。
   - 从「当前 IP」点「查看接入端口」→ 跳转 `#/nms?tab=access&q=<IP>` 并带出证据链。


## 13. NMS 网段发现与 IPAM 主数据边界（v2.6.1 补丁）

### 13.1 定位
LibreNMS 的 `ipv4_networks` / `ipv4_addresses` / `ipv4_mac` 是**设备接口与网关 ARP 视角**，不是终端地址池台账；NMS 网段发现承担「候选网段建议 + 差异对账 + MAC/占用证据补全」，**不替代 IPAM 的网段规划、使用人/备注与扫描任务**。

### 13.2 数据源与口径
- 只读 API（现有 `X-Auth-Token`，路径必须带 `resources` 前缀）：`/api/v0/resources/ip/networks/ipv4`、`/api/v0/resources/ip/addresses/ipv4`、`/api/v0/resources/ip/arp/all`；按 120s TTL 缓存在 `NmsRuntime`，`PUT /api/admin/nms/settings` 时失效。
- 分类优先级：非 RFC1918（回环/特殊/公网）→ 互联段（≥/29）→ 小掩码（/25–/28）→ 精确匹配 IPAM（`matched`）→ 与 IPAM 重叠（`ipam_overlap`）→ ARP 主机数 < `min_arp`（`sparse_arp`）→ 否则 `new` 待导入。
- 导入仅接受 `new` 网段，按 `ipam::Cidr::hosts(MAX_HOSTS_PER_NETWORK=4094)` 展开地址池；已存在或重叠均跳过并回报原因。
- ARP 回填仅作用于 `mac=''` 且 `status IN ('available','allocated')` 的行；同一 IP 存在多个不同 MAC 或已有 MAC 与 ARP 不一致时跳过并计数，不覆盖人工维护值；写入来源标记 `probe_method='nms_arp'` 与审计 `nms.arp.backfill` / `nms.subnet.import`。

### 13.3 接口与界面
| 接口 | 用途 |
|---|---|
| `GET /api/admin/nms/subnets?status=all\|new\|matched\|filtered&min_arp=2&refresh=1` | 候选网段、差异统计、仅 IPAM 规划网段与 ARP 补全潜力 |
| `POST /api/admin/nms/subnets/import` | 人工确认导入选中候选网段（可附名称前缀/站点/VLAN/备注与 `backfill`） |
| `POST /api/admin/nms/arp/backfill` | 按 ARP 证据补空 MAC 与可用地址占用（可选 `cidr` 过滤） |

前端入口：`#/ipam?tab=discovery`（`pages/ipam/DiscoveryTab.tsx`），支持按状态/ CIDR 筛选、勾选待导入网段、批量导入及一键 ARP 回填；不改变既有深链参数与接口结构。
