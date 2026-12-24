# 网络管理系统（NMS）开发计划（方案 B：LibreNMS 集成）

> 版本：2026-12-24 修订，对应 v2.5.0；基线为现场已运行的 LibreNMS `26.12.0`（64 台设备、3420 个端口、1478 个传感器、95 条 LLDP 链路、31885 条 FDB 记录）。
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

## 3. 后续路线

| 批次 | 版本 | 范围 | 说明 |
|---|---|---|---|
| 拓扑可视化 | v2.5.x | 基于 `nms_links` 95 条已解析 LLDP 链路渲染分层 SVG 拓扑（核心→汇聚→接入），叠加设备状态、Down 端口、资产编码、链路速率；支持搜索定位、点击进设备详情、布局坐标保存 | 不新做 LLDP/CDP 发现；发现已由 LibreNMS 完成。约 1.5–2 人日 |
| 统一告警与对账 | v2.6.0 | 合并展示 NMS 告警与终端 `device_alerts`/`ping_*`；输出未关联资产设备、Down 端口清单、高利用率端口 TopN、设备↔资产台账差异对账 | 复用现有告警与资产接口 |
| 配置备份 | 按需 | 先确认 LibreNMS 是否已接 Rancid/Oxidized；已有则只同步快照与差异摘要，不重复开发 SSH 客户端；没有再评估只读备份 | 避免自研全套 SSH 备份 |
| 增强 | 按需 | 端口容量预测、合规基线检查、拓扑导出、通知通道、跨系统全局搜索纳入接入定位 | 视现场需求排期 |

## 4. 数据模型（实际表）

| 表 | 用途 |
|---|---|
| `nms_integration_secrets` | 单行加密的 LibreNMS API 令牌（`encrypted_token` BLOB） |
| `nms_devices` | LibreNMS 设备快照 + 资产关联字段（`asset_id/asset_code/asset_name/asset_match/ipam_notes/asset_override`） |
| `nms_interfaces` | 端口快照（主键为 LibreNMS port id），含速率、状态、VLAN、MAC、实时速率与错包缓存 |
| `nms_links` | LLDP/CDP 链路快照与已解析对端设备 |
| `nms_alerts` | 活动告警快照 + 本地确认信息（`ack_by/ack_at/ack_note`） |
| `nms_fdb` | FDB 端口 MAC 学习表快照（`ports_fdb_id` 主键、`device_id/port_id/mac/vlan/updated_at`） |

`meta` 表键：`nms.settings`（接入地址、同步周期）、`nms.sync_status`（最近同步时间、状态、错误、服务端版本与统计）。

## 5. 接口清单（`/api/admin/nms`）

| 方法 | 路径 | 用途 |
|---|---|---|
| GET | `/overview` | 总览：设备/端口/链路/告警/接入定位统计与接入设置 |
| GET | `/devices` | 设备列表，支持 `q/status/type/linked` |
| GET | `/devices/{id}` | 设备详情 + `device_url/ports_url` 深链 |
| PUT | `/devices/{id}/asset` | 手动关联/解除资产（置 `asset_override=1`） |
| GET | `/devices/{id}/interfaces` | 端口表，按需叠加 LibreNMS 实时速率/利用率/错包 |
| GET | `/devices/{id}/access` | 该设备端口 → 终端反查 |
| GET | `/access?q=&limit=` | 终端 IP/MAC/主机名/资产线索 → 接入端口定位 |
| GET | `/links` | LLDP 链路列表，支持 `device_id` |
| GET | `/alerts` | 告警列表，支持 `status/severity/device_id` |
| POST | `/alerts/{id}/ack` | 告警本地确认（写审计，不修改 LibreNMS） |
| GET/PUT | `/settings` | 读取/保存 LibreNMS 地址、同步周期与只读令牌 |
| POST | `/settings/test` | 测试连接，返回版本与规模统计 |
| POST | `/sync` | 立即执行一次只读同步 |

所有接口需管理员 Basic 认证；写操作写 `admin_audit_log`。前端深链：`#/nms?tab=overview|devices|alerts|links|access|settings`、`#/nms/devices/<id>?tab=overview|interfaces|access|links|metrics|alerts`。

## 6. 安全与运维约束

- LibreNMS API 令牌仅以 AES-256-GCM 密文存储，主密钥为数据卷内 `nms.key`（32 字节 0600）；接口只返回 `token_configured` / `token_masked`；**备份数据库时必须一并备份 `nms.key`**。令牌在对话或日志中泄露后应在 LibreNMS 侧轮换并重新录入。
- LibreNMS 侧始终只读：不修改设备、告警、通知或轮询配置；不保存 v0 响应中的 SNMP `community`。
- FDB 快照随周期同步全量替换（在单一事务内），约 3 万条记录写入开销可控；LibreNMS 旧版本无 `/api/v0/resources/fdb` 时降级为空表，不影响其余同步。
- 接入定位结果为只读推断证据链，不写回终端绑定或 IPAM 台账；端口 Down、多端口命中会自动降低置信度。

## 7. 测试与验证策略

- 后端单元/集成测试：mock LibreNMS v1/v0 服务覆盖令牌加密、白名单解析、同步幂等迁移、资产关联、实时端口值、FDB 同步与接入定位/设备反查接口。
- 前端 `pnpm verify`：lint、typecheck、vitest、构建与 JS/CSS 体积预算（500 KB / 60 KB）。
- 线上验收：真实同步后核对设备/端口/链路/FDB 数量、按已知终端 IP 查询能定位到交换机端口、接口响应无令牌与 `community` 泄漏、无头浏览器验证各标签渲染。

## 8. 风险与对策

1. **FDB 时效**：LibreNMS 的 FDB 记录依赖其自身轮询周期，终端刚接入时可能尚未学习到；页面展示 FDB 最近学习时间与同步时间，必要时执行立即同步。
2. **多端口命中**：同一终端 MAC 同时出现在级联/冗余链路的多个端口，置信度会下调并并列展示，需结合端口状态与 LLDP 链路判断。
3. **终端身份缺失**：仅在 `device_ip_bindings` / `ipam_addresses` 有 MAC 的终端能显示主机名与 IP；其余以「未识别终端 + MAC」展示，可通过补全终端绑定或 IPAM MAC 提升覆盖率。
4. **范围蔓延**：不重复实现 SNMP 轮询、RRD 趋势、LLDP 发现与告警规则；所有采集能力以 LibreNMS 为准。
