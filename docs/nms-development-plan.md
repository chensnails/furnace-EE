# 网络管理系统（NMS）开发计划

> **2026-12-24 修订（v2.4.0，方案 B）**：现场已运行 LibreNMS `26.12.0`（64 台设备、3420 个端口、1478 个传感器、95 条 LLDP 链路），已决定采用「LibreNMS 负责采集/RRD/LLDP/告警，Furnace 负责只读快照、资产/IPAM 关联与统一门户」方案。v2.4.0 移除了 v2.3.0 的自研 SNMP v2c 凭证/轮询/本地采样与告警判定，改为对接 LibreNMS 只读 API；本文下文 P0–P3 的自研设计作为历史基线保留，不再按该路线继续开发。
>
> 版本：2026-12-24 拟定，对应基线 v2.2.5；2026-12-24 已交付 P0+P1（v2.3.0），P2/P3 待排期。
> 定位：在 Furnace 既有桌面运维 / 资产 / IPAM 之上，补齐网络设备、端口链路、拓扑与配置备份的统一管理；不依赖在交换机/路由器上安装客户端，由服务端主动轮询并与终端侧已有数据融合。

## 1. 现状与可复用基线

| 已有能力 | 位置 | 可复用方式 |
|---|---|---|
| 服务端容器 `network_mode: host`，可直达 LAN | `docker/compose.yaml` | 直接对网段/网络设备发起 SNMP(UDP 161)、ICMP、ARP、SSH(22) |
| 网段扫描、地址台账、ARP/MAC 采集、异步扫描与计划任务 | `crates/server/src/ipam.rs`、`ipam/scan.rs` | 复用为 NMS 网段发现与候选设备列表；`ipam_addresses` 地址归属联动 |
| 终端网卡遥测（速率/链路速率/MAC/IP）、WiFi 遥测、网络统计采样 | `crates/protocol/src/lib.rs`、`db.rs` | 拓扑中的终端节点与接口状态对照 |
| 终端连通性探测（server/gateway/internet，ICMP+TCP）与 `ping_*` 告警 | `crates/probe/src/connectivity.rs`、`monitor.rs` | 网络告警页统一展示；出口/网关可用性交叉验证 |
| 设备-IP-MAC 绑定与虚拟网卡识别 | `linkage.rs`（`device_ip_bindings`） | 终端 → 接入交换机端口归属（结合 bridge FDB / LLDP） |
| 服务端定时任务模式 | `linkage::start_scheduler`、`maintenance::start_scheduler` | 新增 `nms::start_scheduler` 与每日维护清理项 |
| 密钥加密（ring AEAD）与审计日志 | `api.rs` 的 `encrypt_probe_token` 思路、`admin_audit_log` | 新增独立 NMS 主密钥加密 SNMP/SSH 凭证；写操作审计 |
| 前端 React 19 + antd 6 页面框架、深链约定、`/api/admin/*` 鉴权 | `crates/server/web/src` | `#/nms` 占位页改造为多标签工作台，沿用查询参数深链 |

现状：v2.3.0 已交付 P0+P1，侧栏「网络管理」与 `NmsPage.tsx` 已从占位页改为工作台，`subsystems.rs` 中 `nms` 已为 `active` 并输出设备/端口/告警指标；P2（拓扑发现）与 P3（配置备份）仍未实现。

实现说明（v2.3.0）：实际落地 `nms_credentials`、`nms_devices`、`nms_interfaces`、`nms_interface_samples`、`nms_device_samples`、`nms_alerts` 6 张表与 `meta` 键 `nms.settings`（轮询与告警阈值），P2/P3 相关表（`nms_links`、`nms_topology_positions`、`nms_discovery_*`、`nms_config_backups`）待对应阶段迁移时创建。SNMP v2c 为纯 Rust 自实现（BER 编解码 + UDP，无新增 crate 依赖）；凭证加密使用现有 `ring` AEAD 与独立主密钥 `<数据库目录>/nms.key`（0600）。管理端深链实际为 `#/nms?tab=overview|devices|alerts|credentials|settings` 与 `#/nms/devices/<id>?tab=overview|interfaces|metrics|alerts`。

## 2. 目标架构

```
网络设备(交换机/路由/防火墙/AP)      服务端扫描(IPAM)      终端 agnet(已有)
        │ SNMP v2c/v3 · SSH                │ ICMP/ARP/端口指纹        │ 网卡/WiFi/连通性/MAC
        ▼                                 ▼                         ▼
              服务端 nms 引擎：轮询调度 · 发现/拓扑 · 告警评估 · 配置备份
                                        │
              SQLite nms_* 表 + /data/nms-configs/ 配置文件
                                        │ /api/admin/nms/*
              管理端：总览 · 设备 · 端口/指标 · 拓扑 · 发现 · 配置 · 告警
```

- **服务端**：新增 `crates/server/src/nms.rs` 与 `nms/` 模块（`credentials`、`devices`、`snmp`、`discovery`、`poll`、`links`、`topology`、`configs`、`alerts`），在 `api.rs` 注册 `/api/admin/nms/*`，`main.rs` 启动调度任务，`maintenance.rs` 增加采样与备份轮转。
- **采集端**：不需要改终端 `furnace-agnet`；网络设备由服务端主动采集。终端数据继续走既有 `/api/upload`、`/api/telemetry`、`/api/probe/*` 通道。
- **前端**：重写 `pages/NmsPage.tsx` 为工作台；新增 `pages/nms/` 子组件与 `lib/nms.ts` 枚举文案；`router.ts` 增加 NMS 设备详情路由；侧栏去掉「待开发」Tag；`SubsystemsPage` 与 `subsystems.rs` 将 `nms` 改为 `active` 并输出指标。

### 依赖选型

- **SNMP**：优先纯 Rust crate（v1/v2c 的 Get / GetBulk / Walk），避免引入 C 依赖影响 Docker 与 Windows CI；SNMPv3 作为后续增强（若纯 Rust 实现不完整，再评估 `net-snmp` 或自实现 USM）。
- **SSH 配置备份**：纯 Rust `russh`（密码/密钥认证），不依赖镜像内 `sshpass`；仅执行只读命令。
- **构建约束**：新增依赖须同时通过 Windows（客户端与 dev 构建）与 Linux（Docker 服务端构建），并关注 release 产物体积与编译时长。

## 3. 数据模型（SQLite，新表 `nms_*`）

| 表 | 关键字段 | 说明 |
|---|---|---|
| `nms_credentials` | id, name, kind(`snmp_v2c`/`snmp_v3`/`ssh`), username, auth_protocol, priv_protocol, encrypted_secret BLOB, created_at, updated_at | 明文永不出接口；独立主密钥 `/data/nms.key`（0600，首次启动生成）用 ring AEAD 加密，避免随管理员令牌轮换失效 |
| `nms_devices` | id, name, mgmt_ip UNIQUE, device_type, vendor, model, serial, os_version, sys_object_id, location, rack, credential_id, poll_interval_sec, enabled, status(`unknown`/`up`/`down`), last_poll_at, last_success_at, last_error, uptime_seconds, notes, created_at, updated_at, deleted_at | 软删除沿用 `deleted_at` 约定；`mgmt_ip` 与 `ipam_addresses` 可互查 |
| `nms_interfaces` | device_id, if_index, if_name, if_descr, if_alias, if_type, admin_status, oper_status, speed_bps, mac_address, mtu, ip_addresses JSON, last_change_at, updated_at；PK(device_id, if_index) | IF-MIB `ifTable` + `ifXTable` 快照 |
| `nms_interface_samples` | device_id, if_index, sampled_at, in_bps, out_bps, in_errors, out_errors, oper_status | 时间序列，按保留期清理（默认 30 天） |
| `nms_device_samples` | device_id, sampled_at, cpu_percent, mem_percent, temperature_c, uptime_seconds, extra JSON | 设备级指标；私有 MIB 取不到时字段为空并前端显示「未采集」 |
| `nms_links` | id, local_device_id, local_if_index, remote_device_id, remote_if_index, remote_client_id, remote_name, remote_port, protocol(`lldp`/`cdp`/`arp`/`bridge`/`manual`), state(`active`/`stale`/`manual`), confidence, first_seen_at, last_seen_at | 物理邻居与二层归属统一建模；`remote_client_id` 指向终端 `clients.client_id` |
| `nms_topology_positions` | device_id PK, x, y, updated_at | 拓扑画布手动布局持久化 |
| `nms_discovery_runs` | id, network_id/cidr, status, progress, total, found, started_at, finished_at, error | 网段发现任务（异步，沿用 IPAM 扫描任务模式与主机上限） |
| `nms_discovery_candidates` | id, run_id, ip, mac, vendor, hostname, method, sys_descr, sys_object_id, candidate_type, already_managed | 发现结果，勾选后纳管 |
| `nms_config_backups` | id, device_id, captured_at, trigger(`manual`/`scheduled`), status, error, sha256, size_bytes, storage_path, changed, diff_summary JSON | 配置正文存 `/data/nms-configs/<device_id>/<ts>.cfg`（0600，数据卷内），DB 存元数据与差异摘要 |
| `nms_alerts` | id, device_id, kind, severity, active, detail_json, first_seen_at, last_seen_at, resolved_at, ack_by, ack_at, ack_note | 与终端 `device_alerts` 独立，告警页按来源合并展示 |
| `nms_settings`（或 meta 键） | 轮询默认间隔、阈值、保留期、并发上限 | 复用 `meta` 表键值即可，不必单表 |

## 4. 功能范围与分期

### P0 设备纳管与轮询底座（v2.3.0 已交付）

- 凭证管理：SNMP v2c（community）、SSH（用户+密码/密钥）；新增/编辑/删除、测试连通；列表仅返回「已配置/未配置」与掩码。
- 设备纳管：手工新增（管理 IP、类型、厂商、位置、凭证、轮询间隔）、批量导入（CSV 粘贴）、软删除、启停用。
- SNMP 探测：读取 `sysDescr`、`sysObjectID`、`sysName`、`sysUpTime`、`sysContact`、`sysLocation`；基于 `sysObjectID` 前缀 + `sysDescr` 关键字识别厂商/型号/设备类型（华为、华三、思科、锐捷、中兴、HPE、飞塔、TP-Link 等），允许人工覆盖。
- 轮询调度：`nms::start_scheduler` 每 15s 扫描到期设备，并发上限 16，单设备超时预算（SNMP 3s/请求、总 20s），写 `nms_devices` 状态与 `last_error`；支持「立即轮询」。
- 管理端：`#/nms?tab=overview` 总览（纳管数、在线/离线、端口 up/down、活动告警、最近轮询）、`#/nms?tab=devices` 设备列表与筛选、`#/nms/devices/<id>` 设备详情骨架（概览/端口/指标/告警 占位）。
- 配置：凭证与离线阈值（连续 3 次失败判离线；恢复 1 次成功即恢复）。
- 验收：可添加真实交换机（或测试模拟 SNMP 服务）并在 1 个轮询周期内显示 up、厂商/型号、接口表；离线后产生/恢复告警；所有写操作进入审计日志。

### P1 端口与链路监控、网络告警（v2.3.0 已交付）

- 接口采集：IF-MIB `ifDescr`/`ifName`/`ifAlias`/`ifAdminStatus`/`ifOperStatus`/`ifSpeed`/`ifHighSpeed`/`ifPhysAddress`/`ifMtu`/`ifLastChange`，64 位计数器 `ifHCInOctets`/`ifHCOutOctets`/`ifHCInUcastPkts` 等；按速率换算 bps 与利用率。
- 接口状态变化：up/down 翻转记录事件与告警；物理端口筛选（排除 loopback/VLAN 虚接口展示噪音，可切换显示全部）。
- 指标趋势：设备详情「端口」表（状态/速率/实时 bps/利用率/错包/丢包）+ 单端口或设备聚合趋势图（1h/24h/7d）；CPU/内存/温度按厂商私有 MIB 尽力采集（华为/H3C/Cisco 常见 OID 表），失败显示「未采集」。
- 网络告警：设备失联、端口 down、链路 down、带宽利用率超阈值（默认 80% 持续 5 分钟）、错包率超阈值；活动告警唯一约束 + 周期记录（沿用 `alert_occurrences` 模式），支持确认与恢复。
- 告警中心：NMS 告警页 + 既有告警页增加「网络设备」来源筛选；`subsystems.rs` 的 `nms` 指标接入（设备数、在线数、活动告警、端口 down 数）。
- 采样保留：`maintenance.rs` 每日清理过期 `nms_interface_samples`/`nms_device_samples`（环境变量 `FURNACE_NMS_METRICS_RETENTION_DAYS`，默认 30）。
- 验收：端口 up/down 阈值判定单测；生产或模拟设备持续采样 24h 数据可查、趋势图正常；告警可确认并在恢复后自动关闭。

### P2 拓扑发现与拓扑视图（v2.4.0）

- LLDP 发现：LLDP-MIB 本地/远端表（`1.0.8802.1.1.2.1.4.1`），CDP（思科）兼容采集；解析远端 sysName/端口/管理地址，匹配已纳管设备生成 `nms_links(protocol=lldp/cdp)`。
- 二层归属兜底：Bridge-MIB FDB + 设备侧 ARP/ND 表，把终端 MAC 定位到接入交换机端口；结合 `device_ip_bindings` 与 `clients` 生成 `remote_client_id` 链接（终端节点显示主机名、IP、接入端口）。
- 拓扑视图：`#/nms?tab=topology` 基于 SVG/Canvas 分层布局（核心→汇聚→接入→终端/服务器），节点按类型图标与状态着色，链路按速率/利用率/状态标注；支持缩放、拖拽、按位置/类型/状态筛选、搜索定位；布局坐标可保存（`nms_topology_positions`）；点击节点进入设备详情，点击终端进入设备详情。
- 人工修正：手动添加/删除链路、合并重复节点、标记未识别邻居；拓扑变更（新增/丢失邻居）产生提示事件。
- 网段发现：`#/nms?tab=discovery` 复用 IPAM 扫描引擎对指定网段/已规划网段做 ICMP/ARP/TCP 端口指纹探测，对存活主机尝试 SNMP 探测，输出候选设备列表，勾选后一键纳管（自动关联凭证与类型）。
- 验收：拓扑接口返回 `nodes/links` 图结构；LLDP 双端互证去重；无 LLDP 环境下可通过 FDB/ARP 将终端挂到正确交换机端口；拓扑在 100 设备规模下渲染流畅（视口裁剪）。

### P3 配置备份与版本对比（v2.5.0）

- SSH 备份：`russh` 密码/密钥认证；厂商命令适配（华为/H3C `display current-configuration`、Cisco/锐捷 `show running-config`、HPE/Aruba 等），进入分页关闭（`screen-length 0 temporary` / `terminal length 0`），只读超时保护；主机密钥指纹首次记录、变化时告警（防中间人）。
- 存储与轮转：`nms_config_backups` 元数据 + `/data/nms-configs/` 正文（0600）；每设备只保留最近 N 份（环境变量 `FURNACE_NMS_CONFIG_KEEP`，默认 10），手工/部署前保护标记可选。
- 定时与手动：按设备计划（每日/每周或 Cron 简化版：间隔小时）执行；支持「立即备份」；失败原因落库并在设备详情提示。
- 版本对比：与上一份或指定版本做逐行 unified diff，前端代码高亮（新增/删除/变更行）；配置未变化时不保存新文件但更新检查时间；配置变化生成 `config_changed` 告警/事件。
- 安全：配置正文查看/下载写审计日志；列表接口不返回正文；前端查看需要显式展开。
- 验收：模拟 SSH 服务器（或测试夹具）覆盖登录、分页关闭、超时、认证失败、中文编码；差异算法单测；保留份数清理单测。

### P4 可选增强（按需排期）

- SNMPv3（USM authPriv）、`nms` 告警 Webhook/邮件通知、多站点/机柜视图、设备型号/厂商识别规则库外置导入、VRF/VLAN 视图、端口流量 TopN 与容量预测、配置合规基线（敏感配置检测）、拓扑导出 PNG/SVG、API 只读令牌。

## 5. 接口设计（前缀 `/api/admin/nms`，沿用管理员会话/主令牌与审计）

| 方法 | 路径 | 用途 |
|---|---|---|
| GET | `/overview` | 总览 KPI（设备数/在线/离线/端口 up/down/活动告警/最近轮询） |
| GET/POST | `/credentials`；PUT/DELETE `/credentials/{id}`；POST `/credentials/{id}/test` | 凭证 CRUD 与测试 |
| GET/POST | `/devices`；GET/PUT/DELETE `/devices/{id}`；POST `/devices/{id}/poll`；POST `/devices/{id}/probe` | 设备 CRUD、立即轮询、SNMP 试连不落库 |
| GET | `/devices/{id}/interfaces`；GET `/devices/{id}/metrics?range=1h\|24h\|7d&if_index=` | 端口表与指标序列 |
| GET/PUT | `/topology`；PUT `/topology/layout` | 拓扑图数据与布局保存 |
| POST/GET | `/discovery`；GET `/discovery/{id}`；GET `/discovery/{id}/candidates`；POST `/discovery/{id}/adopt` | 网段发现任务、候选与批量纳管 |
| GET/POST | `/devices/{id}/configs`（列表/手动备份）；GET `/configs/{id}`；GET `/configs/{id}/diff?against=prev\|{id}` | 配置备份与对比 |
| GET | `/alerts`；POST `/alerts/{id}/ack` | 网络告警列表与确认（或用 `detail.source=nms` 并入 `/api/admin/alerts`） |

前端深链约定（沿用 `lib/router.ts` 模式）：

- `#/nms?tab=overview|devices|topology|discovery|configs|alerts|settings`
- `#/nms/devices/<deviceId>?tab=overview|interfaces|metrics|links|configs|alerts`

## 6. 进度与版本建议

| 批次 | 版本 | 交付范围 | 预估（人日） |
|---|---|---|---|
| P0 | v2.3.0 | 凭证、设备纳管、SNMP 探测与轮询调度、设备列表/详情骨架、总览 KPI、子系总览接入 | 3–4 |
| P1 | v2.3.0 | 接口采集、指标趋势、端口/链路/设备告警、告警中心、保留期清理 | 3–4 |
| P2 | v2.4.0 | LLDP/CDP/FDB 发现、终端接入归属、拓扑视图与布局保存、网段发现与批量纳管 | 4–5 |
| P3 | v2.5.0 | SSH 配置备份、差异对比、定时计划、审计与配置告警 | 3–4 |
| P4 | 按需 | SNMPv3、通知、合规、导出等 | 视需求 |

> 预估为单人开发强度，不含现场设备兼容性调试；每批均包含：数据库迁移、接口、前端页面、单测/前端测试、文档（`program-guide.md`、`api-reference.md`、`CHANGELOG.md`）、CI 全绿、发版与线上部署验证。

## 7. 测试与验证策略

- **无硬件依赖的自动化**：在服务端测试中实现轻量 mock SNMP UDP 应答器（按夹具树响应 v2c GET/GETNEXT/GETBULK），覆盖轮询、接口状态判定、厂商识别与拓扑发现；SSH 备份用本地 mock TCP/SSH 或解析夹具单测。
- **纯函数单测**：OID 解析、速率/利用率计算、阈值与去抖判定、邻居对称去重、配置 diff、保留期清理 SQL。
- **前端**：`vitest` 覆盖拓扑布局/过滤与 NMS 工具函数；`pnpm verify`（lint/typecheck/test/build:check，JS 预算 500 KB / CSS 60 KB 内）；Playwright 以 mock API 跑设备列表、详情、拓扑与配置对比关键路径。
- **线上验收**：先在测试网段选 1–2 台交换机（只读 SNMP community）验证发现/端口/采样；确认无凭证明文落日志、无越权接口；`docker stats` 观察轮询周期 CPU 与 SQLite 体积增长。

## 8. 主要风险与对策

1. **SNMP 生态**：纯 Rust v2c 成熟但 v3 支持参差；先 v2c 落地，v3 单独评估，必要时镜像装 `net-snmp` 作为兜底但保持默认纯 Rust。
2. **厂商私有 MIB 不可得**：CPU/内存/温度/型号识别按已知 OID 表尽力采集，识别不到不阻塞主流程，前端明确「未采集/未识别」，允许手工修正。
3. **凭证安全**：独立主密钥文件（0600）+ AEAD，密钥丢失需重新录入；API 永不回传明文；查看配置正文/下载写审计；SSH 主机指纹变化显式告警。
4. **拓扑准确性**：LLDP/CDP 在接入层可能关闭，必须有 FDB/ARP 兜底与人工修正；区分「物理连线（LLDP）」与「二层归属（FDB/ARP）」采用不同 `protocol/confidence`，避免误把终端当交换机。
5. **资源与规模**：轮询限并发（16）与单设备超时预算；采样批量写入事务；大网段发现复用 IPAM 最大主机数限制；数据清理纳入每日维护；前端拓扑按视口渲染。
6. **范围蔓延**：首版不做无线控制器深度管理、不做流量镜像/抓包、不做网管协议（Telnet/SNMP Trap 接收站）；这些列入 P4 或不做。
