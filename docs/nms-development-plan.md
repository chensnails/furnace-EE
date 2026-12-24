# 网络管理系统（NMS）开发计划（方案 B：LibreNMS 集成）

> 版本：2026-12-24 修订，对应 v2.6.0；基线为现场已运行的 LibreNMS `26.12.0`（64 台设备、3420 个端口、1478 个传感器、95 条 LLDP 链路、32343 条 FDB 记录）。
>
> **重要**：v2.3.0 曾按「纯自研 SNMP v2c 采集」路线交付 P0+P1；v2.4.0 已按方案 B 全面切换为「复用现有 LibreNMS 只读 API」，并移除自研 SNMP 凭证、轮询、本地采样与告警判定。原自研 P0–P3 设计已废弃，后续不再沿该路线开发。

## 1. 分工边界

| 系统 | 职责 | 不重复做的事 |
|---|---|---|
| **LibreNMS** | SNMP v2c/v3 轮询、厂商/型号识别、RRD 历史指标、LLDP 发现、FDB 地址表采集、告警规则与 Trap/Syslog | 不承担资产台账、IPAM 与终端代理融合 |
| **Furnace** | 只读快照同步、资产/IPAM/终端关联、终端接入端口定位、统一中文门户、权限与审计、深链跳转 | 不再自建 SNMP 客户端、采样库与告警判定引擎 |

现场 LibreNMS 已提供完整采集与告警能力，Furnace 的独有价值在于把**网络设备、IT 资产、IPAM 地址、终端网卡与桌面运维数据**串成闭环。

## 2. 已交付

### v2.4.0 · LibreNMS 只读集成（已上线）

- 适配器 `crates/server/src/nms/librenms.rs`：隔离 `/api/v1/*`（`Authorization: Bearer`）与 `/api/v0/*`（`X-Auth-Token`）鉴权，白名单解析设备、端口、LLDP 链路、活动告警与端口实时速率；v0 明文 SNMP `community` 不解析、不落库、不记日志。
- 同步引擎 `crates/server/src/nms.rs`：接入地址与只读令牌配置、令牌用 `nms.key`（32 字节 0600）AES-256-GCM 加密、周期快照同步、60 秒端口实时值缓存、资产自动关联（序列号 → 管理 IP/系统名 → IPAM 备注，人工关联置 `asset_override=1`）、同步错误记录与审计。
- 前端工作台：`#/nms?tab=overview|devices|alerts|links|settings` 与 `#/nms/devices/<id>?tab=overview|interfaces|links|metrics|alerts`，含设备详情、端口实时值、LLDP 链路、LibreNMS 图表深链与告警本地确认。
- 线上实测：64 台设备、3420 个端口、95 条 LLDP 链路（100% 解析对端）、53 台自动关联资产（其余 11 台待人工核对）。

### v2.5.0 · 终端 → 接入交换机端口定位（本版本）

利用 LibreNMS 已采集的 `/api/v0/resources/fdb`（31885 条记录、3212 个终端 MAC、979 个活跃接入端口、端口 ID 与 `nms_interfaces.id` 100% 对齐），与 Furnace 的 `device_ip_bindings`、`clients`、`ipam_addresses` 做只读融合：

- 新增 `nms_fdb` 同步表与 `crates/server/src/nms/access.rs` 融合查询模块；同步报告与审计增加 FDB 条数。
- `GET /api/admin/nms/access?q=`：按终端 IP、MAC（冒号/横线/无分隔任意格式）、主机名、IPAM 备注或资产线索查询接入交换机、端口、VLAN、速率、状态、证据链与置信度；空查询返回已识别终端及最近活跃的匿名 FDB 记录。
- `GET /api/admin/nms/devices/{id}/access`：单台交换机端口 → 终端反查。
- 总览 `access` 指标：FDB 学习 MAC 数、活跃接入端口、已识别终端、定位覆盖率。
- 前端新增「接入定位」标签与设备详情「接入终端」标签；按 IP/MAC/主机名搜索，结果可跳转设备详情与 LibreNMS 端口视图。
- 置信度口径：终端 agent 绑定 95 / 人工绑定 92 / IPAM MAC 90 / 仅 FDB 命中 70；Down 端口 −15、非物理端口（聚合/上联口）−20、同 MAC 多端口命中 −5、端口学习 MAC 超过 50 个时按 `ceil(log2(mac_count/50))` 最多再 −20，区间 30–99。同一 MAC 被多台交换机学习时按置信度与端口扇出选出最佳接入端口（`primary=true`），前端默认只显示最佳匹配，可展开查看全部候选。证据来源显示为「终端网卡绑定」「IPAM 地址台账」「LibreNMS FDB」等标签，明确告知为只读推断。

### v2.5.1 · 接入终端使用人关联（本版本）

在 v2.5.0 端口定位基础上补齐「具体使用人」关联：`access.rs` 接入 `device_asset_links → it_assets` 人员主数据，并按 IPAM 的 `owner` 与 IP 补匹配；输出 `owner/owner_department/owner_email/owner_code/client_asset_code/owner_match/owner_confidence/owner_evidence`，总览增加 `owner_matched_macs`；前端「接入定位」与设备详情「接入终端」新增使用人列并支持按使用人姓名、工号、部门与资产编码搜索。完整口径见下节。

### v2.6.0 · 统一告警与资产对账（已交付）

- 新增 `crates/server/src/nms/operations.rs` 与「告警与对账」标签（`#/nms?tab=reconcile`）：
  - `GET /api/admin/nms/unified-alerts`：只读合并 LibreNMS 活动告警与终端 `device_alerts`，统一来源/状态/级别/确认入口与计数，支持来源、状态、关键词筛选；两类确认各自独立，仅记录本地知悉状态。
  - `GET /api/admin/nms/operations`：Down 端口按「活动 LLDP 链路中断 / 曾有 FDB 学习 / 空闲预留」三级降噪（线上 1746 个物理 Down 口收敛至 56 个需关注项，折叠 1690 个空闲口），并输出未关联资产明细、候选资产与台账差异汇总（人工覆盖、重复关联、序列号不一致）。
  - `GET /api/admin/nms/high-utilization`：按需读取 LLDP 上联口与 FDB 高扇出端口（最多 60 个候选，复用 60 秒缓存）的实时利用率 TopN，不依赖同步快照中恒为空的利用率字段，也不轮询全部 3420 个端口。

## 3. 终端上线交换机定位与使用人关联（口径说明）

本章节回答「根据 IP 和 MAC 地址自动定位设备从哪台交换机上线，并关联到具体使用人」的数据来源、关联路径、判定规则与异常输出。实现位于 `crates/server/src/nms/access.rs`（只读融合查询），对应接口 `GET /api/admin/nms/access` 与 `GET /api/admin/nms/devices/{id}/access`；所有结论均为**只读推断**，不写回 LibreNMS、终端绑定、IPAM 或资产台账。

### 3.1 数据来源与关联方式

| 来源 | 落地表 / 接口 | 关键字段 | 在定位链中的作用 | 关联键与口径 |
|---|---|---|---|---|
| LibreNMS FDB | `/api/v0/resources/fdb` → `nms_fdb` | `id`、`device_id`、`port_id`、`mac`、`vlan`、`updated_at` | 交换机实际学习到的「端口 ↔ 终端 MAC」，是上线位置的直接证据 | 周期同步在单一事务中全量替换；旧版无此接口时降级为空表 |
| LibreNMS 设备/端口快照 | `/api/v1/devices`、`/api/v1/devices/{id}/ports` → `nms_devices`、`nms_interfaces` | 设备名、管理 IP、资产编码、端口名、速率、状态、物理口标志 | 把 FDB 的 `device_id/port_id` 翻译成「哪台交换机、哪个端口、VLAN、速率、Up/Down」 | `nms_interfaces.id = nms_fdb.port_id`、`nms_devices.id = nms_fdb.device_id` |
| 终端网卡绑定 | `device_ip_bindings` + `clients` | `client_id`、`address`、`mac`、`source`、`state`、`confidence`、`hostname` | 把终端 MAC 关联到终端实体、IP 与主机名 | `lower(replace(replace(mac,':',''),'-',''))` 归一化为 12 位小写十六进制；排除 `state='released'` |
| 终端 ↔ 资产关联 | `device_asset_links` + `it_assets` | `client_id`、`epandian_id`、`state`、`source`、`asset_code`、`user_name`、`user_department`、`user_email`、`user_code` | **具体使用人**的主来源，提供姓名、部门、邮箱、工号与资产编码 | `device_asset_links.client_id = device_ip_bindings.client_id`，再 `it_assets.epandian_id = device_asset_links.epandian_id`；排除 `state='released'` |
| IPAM 地址台账 | `ipam_addresses` | `address`、`hostname`、`owner`、`notes`、`mac`、`updated_at` | 补充 IP/MAC 线索与使用人登记；支持 MAC 未登记时按 IP 补匹配 | 优先 `ipam_addresses.mac` 归一化匹配；再用 `ipam_addresses.address = device_ip_bindings.address` 补匹配 |

关联全过程只读；MAC 大小写、冒号/横线/无分隔格式自动归一化，全零与非法 MAC 过滤；不解析、不落库、不返回 LibreNMS v0 响应中的明文 SNMP `community`。

### 3.2 如何通过交换机端口与接入记录定位上线交换机

1. **确定候选 MAC**：输入 IP、MAC、主机名、使用人、部门、工号或资产编码。`query_access` 先通过 `load_identities` 把上述五类数据聚合成「MAC → 身份」索引；若输入可归一化为 MAC，则直接查该 MAC；否则按身份字段匹配得到候选 MAC 集合。空查询返回已识别终端与最近活跃的匿名 FDB 记录。
2. **查 FDB 学习记录**：以候选 MAC 在 `nms_fdb` 中取出全部端口命中，并 JOIN `nms_interfaces`、`nms_devices` 得到接入交换机、端口名、VLAN、速率、Up/Down、物理口标志，同时统计每个端口的学习 MAC 数 `mac_count`（用于识别上联/聚合口扇出）。
3. **计算端口置信度**：基础分取身份来源（agent 绑定 95 / 人工绑定 92 / IPAM 90 / ARP 84 / 仅 FDB 70），再扣：端口非 `up` −15、非物理端口 −20、同 MAC 多端口命中 −5、端口学习 MAC 超过 50 个时按 `ceil(log2(mac_count/50))` 最多再 −20；结果限制在 30–99，并附带「高/中/低」标签与证据链。
4. **选最佳接入端口**：同一 MAC 被多台交换机或多个端口学习时（常见于上联口/聚合口/级联口），按 `(置信度, -mac_count)` 选最高分端口标记 `primary=true`，其余保留为候选；前端默认只显示 `primary`，可展开全部候选。
5. **反向查询**：`GET /api/admin/nms/devices/{id}/access` 以 `device_id` 过滤 FDB，按端口列出该交换机学习到的终端 MAC、主机名、IP、使用人、置信度与证据链，回答「这台交换机每个端口上挂着谁」。
6. **时效与证据**：结果附 `port.fdb_updated_at`（该条 FDB 最近学习时间）与 `summary.fdb_synced_at`（快照同步时间）。终端刚接入但 FDB 尚未学习或尚未同步时，可执行「立即同步」后复查。

### 3.3 如何将 IP/MAC 与人员信息匹配

人员匹配与端口定位是两个独立维度，分别输出 `owner_*` 与 `confidence`，避免把「人是谁」的不确定性混入「端口准不准」。匹配按以下优先级合并，并写入 `owner_evidence` 证据链：

1. **终端 ↔ 资产关联（主路径）**：`MAC → device_ip_bindings(client_id) → device_asset_links → it_assets.user_name`，可同时带回 `user_department`、`user_email`、`user_code`、`asset_code`。同一终端存在多条关联时按「人工确认（confirmed）> 自动建议（suggested）> 历史关联（stale）」择优，人工确认状态可信度 98、自动建议 90、历史关联 70（含 manual 来源时再加档）。
2. **IPAM 按 MAC 登记**：`MAC → ipam_addresses.mac → owner`，标注「IPAM 使用人」，可信度 90。
3. **IPAM 按 IP 补匹配**：当 IPAM 记录未登记 MAC 时，用终端 IP 绑定桥接 `MAC → device_ip_bindings.address → ipam_addresses.address → owner`，标注「IPAM 使用人（按 IP 匹配）」，可信度 90。
4. **多人冲突**：同一 MAC 关联到多个不同 `client_id` 且各自指向不同使用人时，`owner` 取排序首位并标记 `owner_match="多使用人候选"`，不做自动裁决。

前端「接入定位」与设备详情「接入终端」均展示使用人、部门/资产编码与匹配方式标签，并支持直接按使用人姓名、工号、部门或资产编码搜索定位。

### 3.4 匹配不到、多端口与多候选时的输出与处理方式

| 场景 | 接口输出 | 管理端表现与建议处理 |
|---|---|---|
| **FDB 无该 MAC**（终端未上线 / FDB 老化 / 未纳管 / 仅无线关联） | `total=0`、`items=[]`、`primary_total=0` | 提示「未找到该终端的 FDB 接入记录；请核对 IP / MAC / 使用人或执行立即同步」；核对交换机 FDB 学习、LibreNMS 设备纳管与同步周期后重试 |
| **有 FDB 但无身份线索**（匿名 MAC） | `hostname=""`、`ip_addresses=[]`、`owner=""`、`owner_match="未匹配"`、`owner_confidence=0`、`evidence=["LibreNMS FDB"]`，端口置信度基础分 70 | 显示「未识别终端」「未匹配」；安装终端 agnet、补录 IPAM 的 MAC/使用人，或在设备联动视图人工建立终端↔资产关联 |
| **有身份但无使用人** | 返回主机名、IP 与终端绑定证据，`owner_match="未匹配"` | 显示姓名占位「未匹配」；在 IT 资产台账补齐 `user_name` 或对终端↔资产做人工确认关联 |
| **同 MAC 命中多端口**（真实接入口 + 上联/聚合口） | 保留全部命中：`total` 为命中总数，`primary_total` 为最佳匹配终端数；仅最佳端口 `primary=true`，其余 `primary=false`，附 `port.mac_count` 与降分后的置信度 | 默认只显示 `primary` 行；勾选「显示全部 N 条候选端口」展开上联/聚合口；结合 `mac_count`、端口状态与 LLDP 链路人工核对 |
| **多使用人候选** | `owner_match="多使用人候选"`，`owner` 取首位，`owner_evidence` 列出全部人员来源 | 展示橙色「多使用人候选」标签；结合 `client_asset_code`、证据链与资产台账人工确认，不自动改写绑定 |
| **搜索词命中多个终端** | 按 `limit`（默认 50，最大 200）返回，`total` 为命中总数，`primary_total` 为最佳匹配终端数 | 前端分页展示，默认每终端仅一行最佳端口；收窄搜索词或翻页查看 |
| **多端口置信度并列** | 多个同分会同时满足 `primary` 判定条件 | 需结合端口状态、`mac_count` 与 LLDP 链路进一步人工核对 |

LibreNMS 旧版本不提供 `/api/v0/resources/fdb` 时降级为空表，其余同步不受影响；所有查询均不修改 LibreNMS 或本地业务数据。

## 4. 后续路线

| 批次 | 版本 | 范围 | 说明 |
|---|---|---|---|
| 统一告警与对账 | v2.6.0（已交付） | 合并展示 NMS 告警与终端 `device_alerts`；输出未关联资产设备、降噪 Down 端口清单、高利用率端口 TopN、设备↔资产台账差异对账 | 见第 2 节 v2.6.0 |
| 配置备份 | 待评估 | 先确认 LibreNMS 是否已接 Rancid/Oxidized；已有则只同步快照与差异摘要，不重复开发 SSH 客户端；没有再评估只读备份 | 避免自研全套 SSH 备份 |
| 告警通知与协同 | 候选下一版本 | 统一告警接入通知通道（邮件/企微/Webhook），支持订阅规则、抑制与值班升级，与本地确认状态联动 | 复用 v2.6.0 的 `unified-alerts`，无需改 LibreNMS |
| 运维增强 | 按需 | 端口容量预测、合规基线检查、跨系统全局搜索纳入接入定位、14 个无使用人终端 MAC 的人工补录 | 视现场需求排期 |
| 拓扑可视化 | **不做（已决策）** | 原 v2.6.1 分层 SVG 拓扑方案取消，不在 Furnace 内渲染拓扑 | 2026-12-24 决策；链路数据仍通过「链路」标签与 `/nms/links` 提供，拓扑如需查看直接用 LibreNMS 自带页面 |

## 5. 数据模型（实际表）

| 表 | 用途 |
|---|---|
| `nms_integration_secrets` | 单行加密的 LibreNMS API 令牌（`encrypted_token` BLOB） |
| `nms_devices` | LibreNMS 设备快照 + 资产关联字段（`asset_id/asset_code/asset_name/asset_match/ipam_notes/asset_override`） |
| `nms_interfaces` | 端口快照（主键为 LibreNMS port id），含速率、状态、VLAN、MAC、实时速率与错包缓存 |
| `nms_links` | LLDP/CDP 链路快照与已解析对端设备 |
| `nms_alerts` | 活动告警快照 + 本地确认信息（`ack_by/ack_at/ack_note`） |
| `nms_fdb` | FDB 端口 MAC 学习表快照（`ports_fdb_id` 主键、`device_id/port_id/mac/vlan/updated_at`） |

`meta` 表键：`nms.settings`（接入地址、同步周期）、`nms.sync_status`（最近同步时间、状态、错误、服务端版本与统计）。

## 6. 接口清单（`/api/admin/nms`）

| 方法 | 路径 | 用途 |
|---|---|---|
| GET | `/overview` | 总览：设备/端口/链路/告警/接入定位统计与接入设置 |
| GET | `/devices` | 设备列表，支持 `q/status/type/linked` |
| GET | `/devices/{id}` | 设备详情 + `device_url/ports_url` 深链 |
| PUT | `/devices/{id}/asset` | 手动关联/解除资产（置 `asset_override=1`） |
| GET | `/devices/{id}/interfaces` | 端口表，按需叠加 LibreNMS 实时速率/利用率/错包 |
| GET | `/devices/{id}/access` | 该设备端口 → 终端反查 |
| GET | `/access?q=&limit=` | 终端 IP/MAC/主机名/使用人/部门/资产线索 → 接入交换机端口与使用人定位 |
| GET | `/links` | LLDP 链路列表，支持 `device_id` |
| GET | `/alerts` | 告警列表，支持 `status/severity/device_id` |
| POST | `/alerts/{id}/ack` | 告警本地确认（写审计，不修改 LibreNMS） |
| GET | `/unified-alerts` | 合并网络与终端活动告警，支持 `source/status/q` |
| GET | `/operations` | Down 端口降噪清单、未关联资产与台账差异，支持 `include_idle=1` |
| GET | `/high-utilization` | 按需读取上联与高扇出端口实时利用率 TopN，支持 `limit/threshold` |
| GET/PUT | `/settings` | 读取/保存 LibreNMS 地址、同步周期与只读令牌 |
| POST | `/settings/test` | 测试连接，返回版本与规模统计 |
| POST | `/sync` | 立即执行一次只读同步 |

所有接口需管理员 Basic 认证；写操作写 `admin_audit_log`。前端深链：`#/nms?tab=overview|devices|alerts|links|access|settings`、`#/nms/devices/<id>?tab=overview|interfaces|access|links|metrics|alerts`。

## 7. 安全与运维约束

- LibreNMS API 令牌仅以 AES-256-GCM 密文存储，主密钥为数据卷内 `nms.key`（32 字节 0600）；接口只返回 `token_configured` / `token_masked`；**备份数据库时必须一并备份 `nms.key`**。令牌在对话或日志中泄露后应在 LibreNMS 侧轮换并重新录入（P0 已于 2026-12-24 轮换并撤销全部历史令牌）。VRP 设备的 `devices.serial` 可能为空但 `entPhysical` 已采集机箱序列号，可按实体序列号回填以启用自动资产关联；接入定位的 MAC/使用人还可从 `it_assets.raw_json` 结合 LibreNMS `ipv4_mac` 交叉验证后补录 IPAM，但不宜全量导入 ARP MAC 以免 `coverage_percent` 语义失真。
- LibreNMS 侧始终只读：不修改设备、告警、通知或轮询配置；不保存 v0 响应中的 SNMP `community`。
- FDB 快照随周期同步全量替换（在单一事务内），约 3 万条记录写入开销可控；LibreNMS 旧版本无 `/api/v0/resources/fdb` 时降级为空表，不影响其余同步。
- 接入定位结果为只读推断证据链，不写回终端绑定或 IPAM 台账；端口 Down、多端口命中会自动降低置信度。
- 性能约束：数据库采用 WAL 模式 4 连接 RAII 池（`crates/server/src/db_pool.rs`），避免全局单锁；`device_ip_bindings`、`ipam_addresses` 建归一化 MAC 表达式索引；`access_summary` 30 秒共享缓存并在同步后失效；`/nms/access` 有查询词时按 `idx_nms_fdb_mac` 精确取候选 MAC 的 FDB 行；管理端总览 60 秒轮询且带随机抖动。**禁止**写回「按 FDB MAC 相关子查询 + `lower(replace(replace(...)))`」这类不可走索引的统计口径（v2.5.2 曾因此产生 8.8 秒全站阻塞）。
- LibreNMS trap 侧运维（P3）：`snmptrapd -m ALL` 会向 traphandle 子进程导出 `MIBS=ALL`/`MIBDIRS`，导致 PHP `snmp` 扩展每条 trap 重新解析全量 MIB（约 1.2 秒 CPU 浪费）；现场已通过 `config-snmptrapd-p3.sh` 在 `traphandle default` 中加 `/usr/bin/env -u MIBS -u MIBDIRS` 消除该放大，并把设备 `192.168.60.1` 的两类高频无 handler SSH 审计 trap 定向丢弃（原始报文仍由 `-Lo` 记录）。后续如新增高频 trap，应先在 LibreNMS 侧按 OID 过滤或由设备侧抑制，避免事件日志与告警规则被刷屏。

## 8. 测试与验证策略

- 后端单元/集成测试：mock LibreNMS v1/v0 服务覆盖令牌加密、白名单解析、同步幂等迁移、资产关联、实时端口值、FDB 同步与接入定位/设备反查接口。
- 前端 `pnpm verify`：lint、typecheck、vitest、构建与 JS/CSS 体积预算（500 KB / 60 KB）。
- 线上验收：真实同步后核对设备/端口/链路/FDB 数量、按已知终端 IP 查询能定位到交换机端口、接口响应无令牌与 `community` 泄漏、无头浏览器验证各标签渲染。

## 9. 风险与对策

1. **FDB 时效**：LibreNMS 的 FDB 记录依赖其自身轮询周期，终端刚接入时可能尚未学习到；页面展示 FDB 最近学习时间与同步时间，必要时执行立即同步。
2. **多端口命中**：同一终端 MAC 同时出现在级联/冗余链路的多个端口，置信度会下调并并列展示，需结合端口状态与 LLDP 链路判断。
3. **终端身份/使用人缺失**：仅在 `device_ip_bindings` / `ipam_addresses` 有 MAC 的终端能显示主机名与 IP；使用人需该终端已关联 IT 资产并填写 `user_name`，或在 IPAM 中登记 `owner`。其余显示「未识别终端」与「未匹配」标签，可通过补全终端绑定、IPAM MAC/使用人或人工确认终端↔资产关联提升覆盖率。
4. **范围蔓延**：不重复实现 SNMP 轮询、RRD 趋势、LLDP 发现与告警规则；所有采集能力以 LibreNMS 为准。
