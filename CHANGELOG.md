# 更新日志

## 2026-12-25

### NMS 网段发现与 ARP 证据回填（v2.6.1 补丁，不涉及版本号变更）
- **发现数据源**：`crates/server/src/nms/librenms.rs` 新增 LibreNMS v0 只读端点解析与客户端方法：`/api/v0/resources/ip/networks/ipv4`（网段）、`/api/v0/resources/ip/addresses/ipv4`（接口 IP）、`/api/v0/resources/ip/arp/all`（网关 ARP），按 120s TTL 缓存在 `NmsRuntime`；404 兼容旧版，令牌加密与只读边界不变。
- **候选与过滤**：`crates/server/src/nms/discovery.rs` 提供 `GET /api/admin/nms/subnets?status=all|new|matched|filtered&min_arp=2&refresh=1`，按 RFC1918、前缀 ≤/24、与 IPAM 精确匹配/重叠、ARP 活跃主机数对 NMS 网段分类，输出待导入/已匹配/需过滤清单、仅 IPAM 规划网段及 ARP 补全潜力；过滤原因覆盖回环、特殊地址、公网、互联段、小掩码、ARP 稀疏与 IPAM 重叠。
- **人工确认导入与回填**：`POST /api/admin/nms/subnets/import` 仅接受 NMS 发现的 RFC1918 ≤/24 候选，跳过已存在与重叠网段，按 IPAM 上限展开地址池并可选回填 ARP；`POST /api/admin/nms/arp/backfill` 仅补空 MAC 与可用地址的占用状态（`probe_method='nms_arp'`），不覆盖人工使用人/备注/MAC，冲突与多 MAC 跳过并计数。所有写操作记入 `admin_audit_log`。
- **管理端**：IP 管理新增「NMS 网段发现」标签（`#/ipam?tab=discovery`），展示统计、差异清单、网段筛选、批量导入与 ARP 回填；保留现有深链与 DOM/API 结构。
- **验证**：新增后端全链路测试 `NMS网段发现候选过滤导入与ARP回填` 与前端 `DiscoveryTab.test.jsx`；`cargo fmt/clippy/test --workspace --locked`、`pnpm verify`（JS 497.47 KB / 500 KB）、Playwright 25 passed 全绿。规范见 `docs/subsystem-relations.md` 第 13 节。

### 数据关联逻辑与交互逻辑对齐（v2.6.1 补丁，不涉及版本号变更）
- **状态流转**：联动异常限定 `open↔ignored`、`open→resolved`，已恢复终态禁止忽略/重新打开（409）；异常列表返回真实 `total` 与 `truncated`。`crates/server/src/linkage.rs`。
- **地址绑定**：人工重绑未传 MAC 时沿用既有 `mac`/`virtual`，前置占用校验与冲突检测同口径，虚拟网卡不误判冲突；绑定+冲突检测+审计纳入同一事务。
- **资产关联**：解除人工主机关联同步清空 `clients` override 与 `client_assets` 旧值回显，响应返回 `auto_reattach`；`host_candidates` 注入 `linkage` 摘要供前端提前拦截占用冲突。
- **前端同步**：`LinkagePage` 移除已恢复异常的无效操作并展示真实总数/截断提示；`LinkageView` 补齐自动建议的「解除建议」、候选资产占用禁用、当前 IP 的「查看接入端口」「解除绑定」「绑定地址」；`AddressesTab` 展示非活跃绑定状态；`lib/linkage.ts` 新增 `assetOccupiedBy`。
- **验证与文档**：新增 4 个后端单测与 4 个前端用例，全工作区 `cargo fmt/clippy/test` 与 `pnpm verify` 全绿（JS 495.21 KB / 500 KB）；问题点、交互流程对齐表与回归要点见 `docs/subsystem-relations.md` 第 12 节。

## 2026-12-24

### 2.6.1 发布说明
- 2.6.0 基础上合入两项补丁：agnet 缓存目录自动清理（防止历史安装包造成版本误判）与 IP 地址直达接入端口；版本号升至 2.6.1。

### IP 地址直达接入端口
- IP 管理 →「IP 地址」清单每行 IP 旁新增定位按钮，点击跳转到 `#/nms?tab=access&q=<IP>`，直接按该 IP 查询接入交换机端口、VLAN、使用人与证据链；`AccessTab` 同步深链 `q` 参数变化。涉及 `AddressesTab.tsx`、`IpamPage.tsx`、`App.tsx`、`AccessTab.tsx`，新增前端单测并更新 `docs/program-guide.md`；`pnpm verify`（lint / typecheck / test / 构建预算）全绿，JS 494.38 KB / 500 KB。

### agnet 缓存目录自动清理与版本一致性
- **现象与根因**：线上 `GET /api/probe/asset/metadata` 与 `/data/agnet-cache/manifest.json` 均为 `2.6.0`、21 台在线 agnet 全为 `2.6.0`，但 `/data/agnet-cache` 长期累积 `1.0.23`–`2.6.0` 共 23 个历史安装包（约 150 MB，含 `furnace-agnet_2.0.6_...exe`），目录浏览时容易误判“服务器缓存仍是 2.0.6”；`2.0.6` 另见于 12 月 17 日历史快照及 15 台离线终端的旧版本。`2.0.6` 并未被当前服务分发。
- **修复**：`crates/server/src/update.rs` 新增 `prune_agnet_cache()` 与 `parse_manifest_version()`，缓存刷新时先按 `manifest.json` 记录的版本清理 `/data/agnet-cache` 中非当前版本的 `furnace-agnet_*.exe` 与残留 `.tmp`（即使当前安装包缺失或 GitHub 不可达，也会清掉孤儿文件），下载新版本写入清单后再清理一次；严格保留 `manifest.json`、当前版本安装包及其他业务文件；新增 `should_prune_cache_file()` 与 `parse_manifest_version()` 单测。`docs/probe.md` 明确「manifest / metadata 接口为唯一版本依据」。
- **线上一次性清理**：重启 `furnace-server` 后任意触发一次缓存检查即自动清理；也可手工执行 `find /data/agnet-cache -maxdepth 1 -type f -name 'furnace-agnet_*_x86_64-pc-windows-msvc.exe' ! -name "furnace-agnet_$(python3 -c 'import json;print(json.load(open("/data/agnet-cache/manifest.json"))["version"])')_x86_64-pc-windows-msvc.exe" -delete` 立即释放约 150 MB。**注意**：保留文件名必须以 `manifest.json` 的 `version` 为准，不能按目录里任意 exe 保留；若误删当前版本 exe 而留下旧版，`cached_agnet()` 会因 SHA-256 不匹配返回空，导致 `/api/probe/asset/metadata` 404，需按 `manifest.json` 的 `sha256` 补回对应版本 exe 并删除孤儿文件。离线终端的旧版本需按管理端生成的安装命令逐台升级。
- **验证**：全工作区 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test --workspace --locked` 全绿。

### 路线调整 · 取消拓扑可视化（不涉及 Furnace 版本）
- 按现场决策**不做拓扑可视化**，原 v2.6.1 分层 SVG 拓扑方案取消；Furnace 继续以「链路」标签与 `GET /api/admin/nms/links` 提供 LLDP 链路查询，拓扑视图直接使用 LibreNMS 自带页面。后续候选项调整为「告警通知与协同」「配置备份（Oxidized/Rancid 评估）」「运维增强」，详见 `docs/nms-development-plan.md` 第 4 节。

### P0 · 数据与安全治理（现场运维，不涉及 Furnace 版本）
- **LibreNMS API 令牌轮换**：撤销历史遗留的 3 条 `personal_access_tokens`（曾在对话中出现），在 LibreNMS 侧新建随机 40 字符令牌 `furnace-p0-20261224` 并经 Furnace `PUT /api/admin/nms/settings` 重新录入（AES-256-GCM 密文存于 `nms_integration_secrets`，接口不回传明文）；触发同步确认 `last_sync_status=ok`、64 台设备正常，`admin_audit_log` 的 `nms.settings.update` 仅记录 `token_updated=true`，无明文泄漏。
- **未关联资产补齐**：11 台未关联设备均因 VRP 系列在 LibreNMS `devices.serial` 为空，而 `entPhysical` 表已采集机箱/主控板序列号；据此回填 10 台设备的 `devices.serial`（并同步到 `nms_devices`），触发同步后由 `auto_link_assets` 按序列号精确匹配，`linked_assets` **53 → 63**，且资产位置与设备 `location` 一致、无重复占用。仅剩 `10.130.20.6`（WiseWay UPS WEB 监控适配器，非网络设备、台账无对应资产）按人工例外置 `asset_override=1`，`operations` 中标注 `suspect_non_network=true`。
- **接入定位覆盖率提升**：从 `it_assets.raw_json` 的自定义字段与 `deviceCode` 提取带使用人的 MAC，经 LibreNMS `ipv4_mac`（ARP 表）与 IPAM 地址交叉验证后，补录 12 条 `ipam_addresses.mac + owner + notes`（注明资产编码来源）；另将 23 条活跃终端 IPv4 绑定的 MAC 补入 IPAM 以保持台账一致。`known_macs` **33 → 45**、`owner_matched_macs` **19 → 31**、覆盖率 **53.2% → 72.6%**；实测 `袁慎希`（`14:b5:cd:6e:83:bf`）可定位到 `10.10-poe` `GigabitEthernet0/0/22`。未全量导入 `ipv4_mac` 中其余 1825 个 ARP MAC，避免网络设备 MAC 撑破 `coverage_percent`（终端绑定 MAC 数 62 为分母）的语义。
- **备份**：变更前后分别备份 `furnace-server.db.bak-p0-20261224` 与 `furnace-server.db.bak-p0-ipam-20261224`；后续仍需人工补录 14 个 FDB 已知但资产台账无使用人的 agent 终端 MAC。

### 统一告警与资产对账（2.6.0）
- **统一告警视图**：新增 `GET /api/admin/nms/unified-alerts`，只读合并 LibreNMS 活动告警快照（`nms_alerts`）与终端侧活动告警（`device_alerts` + `alert_acknowledgements`），统一输出 `source`(network/client)、`target`、`rule`、`severity`、`status`(pending/acknowledged)、`timestamp`、`ack_endpoint` 与分组计数；支持按来源、状态、关键词筛选。两类确认入口各自独立（`/nms/alerts/{id}/ack` 与 `/api/admin/alerts/{client_id}/{kind}/ack`），仅记录本地知悉状态，不修改 LibreNMS 或终端告警历史。
- **运维清单与降噪**：新增 `GET /api/admin/nms/operations`，Down 物理端口按「活动 LLDP 链路中断 / 曾有 FDB 学习 / 空闲预留」分层，默认仅输出需关注项（线上 1746 个物理 Down 口收敛至 56 个需关注项，折叠 1690 个空闲口，−97%），支持 `include_idle=1` 展开全部；同时输出未关联资产明细（标注序列号缺失、疑似非网络设备与按资产名/IP 的候选资产）及台账差异汇总（人工覆盖、重复关联、序列号不一致）。
- **高利用率端口 TopN**：新增 `GET /api/admin/nms/high-utilization`，按需从 LibreNMS v0 实时读取 LLDP 上联口与 FDB 高扇出端口（最多 60 个，复用 60 秒缓存），按阈值（默认 70%）返回 Top 20，避免全量轮询 3420 个端口或依赖同步快照中恒为空的利用率字段。
- **管理端**：「告警与对账」标签（`#/nms?tab=reconcile`）提供统一告警（筛选/本地确认）、Down 端口、资产对账、高利用率端口四个子视图。
- **测试与校验**：新增后端全链路融合口径测试（合并告警、确认态、筛选、Down 端口降噪、资产差异与候选）与前端标签交互测试；全工作区 `cargo test`、Clippy、`pnpm verify`（72 passed，JS 493.68 KB / 500 KB）全绿。
- 版本提升至 2.6.0。

### P3 · LibreNMS snmptrapd trap 流量排查与治理（现场运维，不涉及 Furnace 版本）
- **现象**：`librenms_snmptrapd` 长期占用约 1 核（98–99% CPU），主机负载抬升；`furnace-server` 正常健壮，两者无直接因果但争抢采集资源。
- **根因链（两层放大）**：
  1. 流量侧：设备 `192.168.60.1`（`cd-dc-rt-outlet-60.1`，H3C MSR2600 / Comware）经 `192.168.254.254:3269` 持续上送 SSH 登录/认证失败/断连审计 trap，约 3 条/秒（约 1.1 万条/小时）；其中 `SNMPv2-SMI::mib-2.192.0.1` 与 `SNMPv2-SMI::enterprises.25506.2.22.1.3.0.1` 两类合计占 99.7%，在 LibreNMS 中均无 handler（`Unhandled trap`），却每条都 fork `php /opt/librenms/snmptrap.php` 写 eventlog 并遍历 7 条告警规则。公网 IP 反复尝试 root 登录是这些事件的来源。
  2. 处理侧：`snmptrapd -m ALL -M /opt/librenms/mibs:/opt/librenms/mibs/cisco` 向 traphandle 子进程导出 `MIBS=ALL`/`MIBDIRS`，PHP `snmp` 扩展在 MINIT 阶段每次重新解析全量 MIB（含 Cisco UCS 大 MIB，产生 `Duplicate TEXTUAL-CONVENTION 'CucsStorageControllerId'` 警告），单条 trap CPU 从约 0.20 秒放大至约 1.35 秒（实测 `php -r 'echo 1;'` 带该环境变量即耗时 1.26 秒）；处理不过来还导致 UDP 丢包，掩盖了真实流量。
- **修复（持久化于 LibreNMS compose）**：在 `/etc/s6-overlay/scripts/config-snmptrapd` 的 P3 覆盖脚本中，把 `traphandle default` 调整为经 `/usr/bin/env -u MIBS -u MIBDIRS` 启动 PHP（保留 snmptrapd 自身 OID 文本化），并将上述两类高频无 handler OID（`.1.3.6.1.2.1.192.0.1`、`.1.3.6.1.4.1.25506.2.22.1.3.0.1`）定向交给 `/bin/true`；原始 trap 仍由 `-Lo` 写入容器日志供审计，其他 OID 的 LibreNMS 处理链不受影响。涉事文件：`compose.yml`、`config-snmptrapd-p3.sh`、`snmptrapd-p3.conf`（原 `compose.yml` 已备份为 `compose.yml.bak-p3-20261224`）。
- **实测**：容器 CPU 98.9% → **0.5–1.4%**，单条 PHP trap 处理 1.35 秒 → 约 0.20 秒（吞吐由 0.7 条/秒恢复到 3 条/秒），eventlog 不再被无效 trap 刷屏；发送非过滤 OID 测试 trap 验证 PHP 分派与规则执行仍正常；`furnace-server` 与 LibreNMS 其余容器健康。
- **设备侧 ACL 落地与复验**：用户已在 `192.168.60.1` 上配置基本 ACL 2000（`permit source 10.100.0.0 0.0.255.255`、`permit source 192.168.0.0 0.0.255.255`，显式 `deny source any`）并绑定 `ssh server acl 2000`（配置文本与回滚步骤见本次对话）。复验：管理主机 `10.100.20.51` SSH 握手正常，剩余 SSH trap 仅来自 `10.100.20.51` / `10.100.32.51` 的 `admin` 正常登录，公网爆破源已消失；trap 速率由约 180 条/分钟降至约 15 条/分钟（约 −92%），eventlog 近 5 分钟仅 5 条，`librenms_snmptrapd` CPU 0.00%。
- **后续可选**：在 Comware `info-center` 侧关闭 SSHS 登录日志送 SNMP trap，并按实际运维跳板清单收窄 ACL 网段。

### 数据库与前端轮询性能加固（2.5.3）
- **P1 低成本加固**：`device_ip_bindings`、`ipam_addresses` 增加归一化 MAC 表达式索引；`access_summary` 增加 30 秒共享缓存并在 LibreNMS 同步后失效；`/nms/access` 有查询词时按 `idx_nms_fdb_mac` 精确取候选 MAC 的 FDB 行，避免每次全量加载 3 万条；NMS 总览轮询降为 60 秒且仅在总览标签启用，`usePolling` 支持随机抖动防多标签集中撞锁。
- **P2 结构性改造**：新增 `crates/server/src/db_pool.rs`，将全局单 `Mutex<Connection>` 改为 WAL 模式下 4 连接 RAII 池（标准库 Condvar 实现，内存库自动退化为单连接），慢查询不再阻塞全站接口与遥测写入；每日维护同步清理 `agnet_connectivity` 超保留期明细，避免高频明细表无上限增长。
- **验证**：全工作区 `cargo test`（server 116 passed / 1 ignored）、Clippy、`pnpm verify`（71 passed，JS 490.76 KB / 500 KB）全绿；新增连接池并发复用、汇总缓存失效、连通性保留清理测试。
- 版本提升至 2.5.3。

### 接入定位统计 SQL 性能修复（2.5.2）
- **根因**：`access_summary()` 的 `known_macs` / `owner_matched_macs` 对每个 FDB MAC 执行相关子查询，且 MAC 归一化表达式 `lower(replace(replace(mac,':',''),'-',''))` 不可走索引，线上 31884 条 FDB × 8686 条 IPAM 退化为数千万次字符串运算，单次耗时约 8.8 秒。由于所有数据库操作共用单个 `Mutex<Connection>`，总览 30 秒轮询会排队阻塞全站其他接口与遥测写入。
- **修复**：改为一次性物化归一化 MAC 集合后用 `IN` 命中 `idx_nms_fdb_mac` 索引；线上实测两条 SQL 由 8052 ms / 777 ms 降至 5.1 ms / 6.7 ms，`/api/admin/nms/overview` 与 `/api/admin/nms/access` 由约 7.1 秒降至约 30 ms，结果完全一致。新增覆盖资产使用人、IPAM 按 MAC、IPAM 按 IP 三条人员匹配路径的回归测试。
- 版本提升至 2.5.2。

### 接入终端使用人关联（2.5.1）
- **使用人融合链路**：`crates/server/src/nms/access.rs` 接入 `device_asset_links → it_assets` 人员主数据，按「人工确认 > 自动建议 > 历史关联」择优，并兼容 `ipam_addresses.owner`（按 MAC 或经终端 IP 绑定按 IP 补匹配）。输出 `owner`、`owner_department`、`owner_email`、`owner_code`、`client_asset_code`、`owner_match`、`owner_confidence`、`owner_evidence`，与端口置信度独立呈现；`/nms/overview` 的 `access` 增加 `owner_matched_macs`。
- **搜索与异常口径**：支持按使用人姓名、工号、部门与资产编码搜索；未匹配使用人显示「未匹配」，多人冲突显示「多使用人候选」，无 FDB 命中返回空结果并提示核对或立即同步；多端口仍按置信度与端口扇出选 `primary=true` 最佳接入端口，可展开全部候选。完整数据来源、关联方式与处理口径见 `docs/nms-development-plan.md` 第 3 章。
- **管理端与文档**：「接入定位」与设备详情「接入终端」新增使用人列与匹配方式标签；更新 `docs/api-reference.md`、`docs/program-guide.md`；新增后端人工确认覆盖自动建议、IPAM 按 IP 补匹配与未匹配测试。全工作区 `cargo test`、Clippy、`pnpm verify` 通过。
- 版本提升至 2.5.1。

## 2026-12-24

### 终端接入端口定位（2.5.0）
- **FDB 只读同步**：LibreNMS 适配器新增 `/api/v0/resources/fdb` 解析（白名单归一化 MAC、VLAN、端口 ID、更新时间；旧版本无该端点时降级为空），新增 `nms_fdb` 表并在单次同步事务内全量替换；同步报告与 `nms.sync` 审计增加 FDB 条数。现场实测 31885 条 FDB、3212 个终端 MAC、979 个活跃接入端口，端口 ID 与 `nms_interfaces.id` 100% 对齐。
- **融合定位引擎**：新增 `crates/server/src/nms/access.rs`，只读融合 LibreNMS FDB 与 `device_ip_bindings`、`clients`、`ipam_addresses`，按 IP / MAC（任意分隔符）/ 主机名 / IPAM 与资产线索查询「终端 → 接入交换机端口」；输出端口、VLAN、速率、状态、证据链与置信度（终端 agent 95 / 人工 92 / IPAM 90 / 仅 FDB 70，Down 端口 −15、非物理端口 −20、多端口 −5，区间 30–99）。空查询返回已识别终端与最近活跃匿名 FDB；总览增加 `access` 覆盖率统计。
- **接口**：新增 `GET /api/admin/nms/access?q=&limit=` 与 `GET /api/admin/nms/devices/{id}/access`（交换机端口 → 终端反查）；`/nms/overview` 增加 `access` 字段，同步报告增加 `fdb` 字段。
- **管理端**：新增「接入定位」标签（统计卡 + 搜索 + 证据链/置信度表格 + LibreNMS 端口深链）与设备详情「接入终端」标签；总览增加终端接入定位概览卡片；深链支持 `#/nms?tab=access&q=...` 与 `#/nms/devices/<id>?tab=access`。
- **文档与测试**：重写 `docs/nms-development-plan.md` 为方案 B 真实路线（原自研 P0–P3 已废弃）；更新 `README.md`、`docs/program-guide.md`、`docs/api-reference.md`。后端 mock 全链路测试覆盖 FDB 同步、按 IP/MAC/主机名查询、置信度扣分与设备端口反查；前端新增接入定位测试。全工作区 `cargo test`、Clippy、`pnpm verify` 通过。
- 版本提升至 2.5.0；备份数据库时请一并备份 `nms.key`。

## 2026-12-24

### 网络管理改为复用现有 LibreNMS（2.4.0）
- **架构调整（方案 B）**：现场已有 LibreNMS 采集与告警引擎（64 台设备、3420 个端口、1478 个传感器、95 条 LLDP 链路），v2.4.0 将网络管理从 v2.3.0 的自研 SNMP v2c 轮询切换为「LibreNMS 负责采集/RRD/LLDP/告警，Furnace 负责只读快照、资产与 IPAM 关联、统一中文门户与权限审计」，避免重复开发 SNMP 轮询、指标存储与拓扑发现。
- **LibreNMS 只读适配器**：新增 `crates/server/src/nms/librenms.rs`，隔离 v1（`Authorization: Bearer`）与 v0（`X-Auth-Token`）鉴权差异，支持 `/api/v1/system`、`/api/v0/devices`、`/api/v1/devices/{id}/ports`（分页）、`/api/v0/resources/links`、`/api/v0/alerts` 与 `/api/v0/devices/{host}/ports/{ifName}` 实时端口详情；响应按白名单解析，v0 设备中的明文 SNMP `community` 不落库、不记日志、不返回前端。
- **接入配置与加密**：管理端「接入设置」填写 LibreNMS 根地址、同步周期（60–3600 秒）与只读 API 令牌，支持「测试连接」与「立即同步」。令牌沿用 `ring` AES-256-GCM 与 `<数据库目录>/nms.key` 主密钥加密保存至 `nms_integration_secrets`，接口只返回 `token_configured` / `token_masked`，不回显明文。调度器启动 15 秒后首次同步，之后按周期同步。
- **只读快照与资产关联**：新表 `nms_integration_secrets`、`nms_devices`、`nms_interfaces`、`nms_links`、`nms_alerts`；检测到 v2.3.0 旧架构（`credential_id`/`deleted_at`）时自动清理旧凭证/采样/告警表并迁移，重复启动不清空同步缓存。自动关联优先 `it_assets.serial_no` 精确匹配，其次资产名称包含管理 IP 或系统名，再从 `ipam_addresses.notes` 补 IPAM 备注；支持人工关联/解除并置 `asset_override=1` 不被同步覆盖。
- **接口与管理端**：移除本地 SNMP 凭证/导入/探测/轮询/指标采样接口，新增 `/nms/links`、`/nms/devices/{id}/asset`、`/nms/settings/test`、`/nms/sync`；`/nms/devices/{id}/interfaces` 按需并发读取 LibreNMS 实时速率/利用率/错包并缓存 60 秒；`/nms/devices/{id}` 返回 `device_url` / `ports_url` 深链。工作台标签改为「总览 / 设备 / 告警 / 链路 / 接入设置」，设备详情支持概况、端口、LLDP 链路、LibreNMS 图表入口与告警，告警支持本地确认（不关闭 LibreNMS 告警）。`/api/admin/subsystems` 同步适配新表；每日维护移除 `FURNACE_NMS_METRICS_RETENTION_DAYS`（不再有本地 NMS 采样表）。
- **测试**：后端新增令牌加密不泄漏明文、解析器与地址校验、含 mock LibreNMS 服务的接入/同步/资产关联/端口实时值全链路、旧版架构迁移幂等测试；前端新增 NMS 总览与接入设置测试。全工作区 `cargo test`、Clippy、`pnpm verify` 通过。
- 版本提升至 2.4.0；备份数据库时请一并备份 `nms.key`。

## 2026-12-24

### 网络管理系统（NMS）P0+P1 交付（2.3.0）
- **SNMP v2c 纳管底座**：新增纯 Rust SNMP v2c 客户端（GET / GETNEXT / GETBULK，UDP 超时 3 秒 × 2 次重试，GETBULK 失败自动回退 GETNEXT，无新增 crate 依赖）；按 `sysObjectID` 前缀与 `sysDescr` 识别厂商、型号与设备类型（华为、华三、思科、锐捷、中兴、飞塔、TP-Link、MikroTik、Aruba、HPE、Dell、Netgear、Juniper、Ubiquiti、Brocade、Net-SNMP 等），探测结果可一键填入表单并人工修正。
- **凭证管理**：新增 `/api/admin/nms/credentials` 增删改查与测试连通接口；SNMP 团体字使用独立主密钥文件 `<数据库目录>/nms.key`（32 字节、首次启动生成、权限 0600）以 AES-256-GCM 加密保存，接口只返回掩码与引用设备数，不返回明文；被设备引用的凭证拒绝删除；所有写操作进入审计日志。
- **设备纳管与轮询调度**：设备新增、编辑、软删除、启停用与批量导入（每行 `名称,管理IP[,类型[,位置]]`，单次最多 200 行，部分失败返回跳过原因）；调度器每 15 秒扫描到期设备，并发上限 16，默认轮询间隔 300 秒（设备可单独覆盖，0 表示继承全局）；支持「立即轮询」与「探测系统信息」；编辑时传 `credential_id: 0` 可解除凭证绑定。
- **端口采集**：轮询 IF-MIB `ifTable` / `ifXTable` 获取端口名称、描述、管理/运行状态、链路速率、64 位流量与错包计数器、MAC、MTU 与最近变化时间；首次采集不做差分，后续按采样间隔计算 bps、利用率与错包增量；物理端口判定排除 Loopback、VLANIF、Tunnel、Null 等虚拟接口，可切换查看全部接口；华为 / H3C / Cisco 私有 MIB 尽力采集 CPU、内存与温度。
- **指标趋势与网络告警**：新增 6 张 `nms_*` 表（凭证、设备、端口快照、端口采样、设备采样、告警），设置保存在 `meta` 键 `nms.settings`；`/api/admin/nms/devices/{id}/metrics` 支持 `1h/24h/7d` 与单端口下钻，端口采样按桶先跨端口聚合再求平均，采样中的错包字段记录每个轮询间隔的增量。告警类型覆盖设备失联（连续失败达到阈值）、端口 Down（up→非 up 翻转）、利用率过高（达到阈值且持续窗口）、错包率过高（错包占比且满足最小样本量）；活动告警按 `(device_id, kind, subject)` 唯一，恢复后自动关闭，支持确认与备注。
- **管理端页面**：重写 `#/nms` 工作台（总览 / 设备 / 告警 / 凭证 / 设置），新增 `#/nms/devices/<id>?tab=overview|interfaces|metrics|alerts` 设备详情深链；侧栏与子系统总览页去掉「待开发」，`/api/admin/subsystems` 接入 NMS 指标（纳管网元、在线设备、端口 Down、活动告警）。
- **采样保留清理**：每日维护任务清理过期的 `nms_interface_samples` 与 `nms_device_samples`，保留天数由 `FURNACE_NMS_METRICS_RETENTION_DAYS` 控制（默认 30 天，`0` 表示关闭）。
- 测试：新增 SNMP 编解码与厂商识别、凭证加密与主密钥加载、模拟 UDP SNMP 代理下的接口与私有指标采集、端口翻转告警、离线阈值与恢复、利用率持续窗口与错包率阈值、设置校验、凭证接口不泄露明文、立即轮询以及过期 NMS 采样清理等测试；前端路由测试补充 NMS 设备详情深链。全工作区 `cargo test`、Clippy、`pnpm verify` 通过。
- 版本提升至 2.3.0；P2（拓扑与发现）与 P3（配置备份）仍按 `docs/nms-development-plan.md` 排期。

## 2026-12-24

### 探针任务鉴权修复与即时刷新闭环（2.2.5）
- **修复探针任务接口 401 导致所有任务无法下发**：鉴权中间件的探针密钥白名单遗漏 `/api/probe/tasks` 与 `/api/probe/tasks/{id}/result`，采集端轮询任务始终返回未授权，任务中心的历史任务长期停留在 `queued`。已放行这两个路径（仅接受绑定到该设备的探针密钥，仍拒绝未绑定设备与管理员令牌规则不变），新增回归测试覆盖创建任务、探针拉取、上报结果与未绑定设备拒绝。
- **即时刷新在清单上传完成后再回执**：`collect` 任务改为同步执行一次完整清单采集并上传，成功后才上报 `done`（失败上报 `failed` 与错误原因），设备详情「立即刷新软件清单」轮询到完成后即可读到新清单，避免此前先回执后采集导致刷新页面仍显示旧数据。
- 版本提升至 2.2.5。

## 2026-12-24

### 软件来源扩展、即时刷新、更新可观测性与存储治理（2.2.4）
- **软件来源扩展（AppX 独立来源）**：采集端新增应用商店包（AppX/MSIX）枚举（`Get-AppxPackage -AllUsers`，排除框架包、资源包与系统签名包），为每项标记 `source="appx"`，与注册表卸载项（缺省 `source`）并存。`/api/admin/software` 聚合按来源分组并返回 `source`；软件基线匹配只使用注册表来源，AppX 不参与应有/受限判定，避免系统包噪音与基线误报。设备详情「软件」页将 AppX 折叠为独立「商店应用（AppX）」区块并提示来源口径。
- **软件清单即时刷新**：探针设备详情「软件」页新增「立即刷新软件清单」按钮，复用既有 `collect` 批量任务（`POST /api/admin/tasks`，`kind=collect`），轮询目标状态直到 `done/failed` 后自动刷新快照详情；离线或旧版采集端超时提示任务已排队。新装/卸载软件不再需要等待最长 6 小时的上报周期。
- **更新检查可观测性**：agnet 下一次策略请求携带上一次更新检查结果（`last_update_ok` / `last_update_error`），服务端写入 `probe_policy_checks` 并在 `GET /api/admin/collection-quality` 返回 `policy_checked_at`、`update_checked_at`、`update_error` 与各版本 `update_errors` 数量。「节点管理」的设备采集情况表新增「更新检查」列（正常/更新异常/仅策略检查/未上报），版本覆盖表新增「更新异常」列。
- **同一物理网卡换机与共享 MAC 预警**：对账时按 MAC 归并活跃绑定，同一 MAC 仅保留最近观测设备为 `active`，旧持有者置 `stale`，修复外接 USB/Type-C 网卡换插导致旧绑定仍参与 IP 冲突而误报 `ip_conflict` 的问题；若多台设备在 2 小时内都观测到同一 MAC，新增 `shared_mac` 异常提示疑似克隆镜像或快速换插，异常列表补充 `client_names` 与前端文案。
- **遥测/快照保留期与自动备份轮转**：服务端每日维护任务按保留期清理过期遥测（默认 90 天）与快照（默认 365 天），并每日生成一份 SQLite 一致性自动备份到 `<数据库目录>/backups`（`furnace-server-auto-YYYYMMDD-HHMMSS.db`，同日重启自动跳过），仅保留最近 5 份自动备份。所有阈值由环境变量 `FURNACE_TELEMETRY_RETENTION_DAYS`、`FURNACE_SNAPSHOT_RETENTION_DAYS`、`FURNACE_BACKUP_KEEP`、`FURNACE_BACKUP_DIR` 控制（0 表示关闭对应项）；手工/部署前备份不在轮转范围内。
- 测试：服务端新增 `shared_mac`/换机接管、维护清理与备份轮转、采集质量更新状态测试；hwinfo 新增 AppX 解析与实机采集测试；版本提升至 2.2.4。

## 2026-12-23

### 软件清单采集补缺（2.2.3）
- **修复 32 位软件整批漏采**：原实现按 `KEY_WOW64_32KEY` 枚举 32 位卸载子键名，但读取 `DisplayName` 等值时 `RegGetValueW` 未带 WOW64 视图标志且按 64 位短路径查询，导致 32 位软件因读不到名称被全部跳过。改为显式拼接 `SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall` 路径读取（HKLM 与 HKCU 同步补齐）。
- **补齐多用户按用户安装**：除当前进程 HKCU 外，遍历 `HKEY_USERS` 下所有已加载的真实用户配置单元（`S-1-5-21-*` 且非 `_Classes`），读取其 64 位与 32 位卸载项，解决采集端提权切换为其他管理员账号后原登录用户自装软件（如用户级编辑器、即时通讯工具）漏采的问题；无权限读取的配置单元自动跳过。
- 保持原有口径不变：`SystemComponent=1` 系统组件仍不展示、按 `(名称, 版本, 发行商)` 小写去重、输出字段与排序规则不变；商店 AppX 与绿色便携软件仍不在本口径内。新增软件后清单仍在启动时与每 6 小时全量上报，升级采集端重启即立即触发一次全量上报。
- 新增 3 项单元测试（含 32 位卸载项显式路径回归断言与用户 SID 过滤）。
- **资产大屏健壮性与无障碍修复**：修复资产大屏接口响应缺少统计字段时对 `undefined.toLocaleString()` 直接求值导致整页进入「页面加载失败」错误边界的问题（缺失项显示「—」，排行组件兼容非数组响应）；浅色主题默认 Tag 显式指定高对比配色（消除 axe 颜色对比度告警）；E2E 冒烟脚本资产页期望标题对齐现行「资产系统」，本地完整 E2E 50 项（桌面 25 通过 / 25 按设计跳过）通过。

### 管理端界面视觉统一优化
- **图标体系**：品牌标识改为与 Ant Outlined 同规格的 1.7px 线性炉芯 SVG，配合 40px 圆角主色徽章；侧栏菜单图标统一 16px 并置于 26px 圆角图标容器中，精选/悬停态同步着色；四大子系统卡片图标统一 36px 徽章并按系统语义区分柔和底色。
- **全局搜索**：调整搜索框宽度、34px 高度、8px 圆角与细腻边框，优化占位提示「搜索设备、资产、IP 或序列号…」，补充悬停提亮、聚焦主色光晕与下拉面板圆角/选项悬停样式。
- **导航栏与顶栏**：统一分组标题分隔与字距、菜单项 36px 行高与无位移悬停反馈、告警徽章与「待开发」标签尺寸；连接状态改为胶囊样式，顶栏高度 60px，面包屑与操作区间距重新平衡。
- **排版与响应式**：明确标题/正文/指标字号层级与行距，子系统卡片改为等高弹性布局并对齐底部操作，指标区加虚线分隔；新增 1200px 断点并按 1000/768/640px 逐级收敛间距、搜索框与卡片内边距，桌面/平板/手机视口均保持清晰层次。
- **图标对齐修正**：处理 Ant Design CSS-in-JS 覆盖菜单图标容器 `display` 导致图标偏左上、容器不居中问题，强制 `inline-flex` 居中并增加柔和容器底色；品牌副标题在窄侧栏下禁止折行（避免末字单独掉落），并将「身份」菜单图标替换为 16px 下辨识度更好的 `SolutionOutlined`。

### 从设备手动关联资产（2.2.2）
- 设备详情「资产与地址」新增「手动关联资产」入口：弹窗检索资产台账（支持资产编号、名称、编码、序列号、使用人），单选后建立人工主机关联，并同步设备资产编码与使用人；显示资产当前关联设备，选中已人工占用资产时给出提示。
- `POST /api/admin/linkage/device-asset` 人工确认主机关联时校验重复占用：资产已被其他设备人工确认关联则返回 409 并提示原设备名称，需先解除原关联；资产列表 `q` 查询补充按 `epandian_id` 检索。
- 关联/解除操作增加稳定状态反馈：操作期间禁用同视图其他操作按钮防止重复点击与状态来回切换，完成后保留可关闭的结果提示（含成功与冲突失败原因），弹窗在刷新完成后再关闭。
- 服务端版本提升至 2.2.2。

### 联动噪声治理、异常处置与身份合并联动（2.2.1）
- **虚拟网卡过滤**：地址绑定新增网卡名（`adapter`）与虚拟网卡标记（`virtual`）；识别 Hyper-V/WSL（vEthernet、vSwitch）、VMware（VMnet/VMware Network Adapter）、VirtualBox、VPN/隧道虚拟网卡（名称关键字）及虚拟化厂商 MAC 前缀（`0A:00:27`、`08:00:27`、`00:50:56`、`00:0C:29`、`00:15:5D`、`00:16:3E`、`52:54:00`、`02:42:*`、`00:FF:*` 等）。虚拟网卡绑定仅作为地址台账与设备视图的观测记录，不参与 `ip_conflict` 冲突判定；外接 USB 网卡等真实网卡仍正常参与冲突检测。设备「资产与地址」与 IP 台账为虚拟网卡显示标识。
- **联动异常处置**：新增 `POST /api/admin/linkage/anomalies/{id}/ignore`（忽略并保留记录，后续对账保持忽略）与 `POST /api/admin/linkage/anomalies/{id}/reopen`（恢复为待处理，随下次对账重新判定）；异常列表支持 `status=all`，并返回 `subject_name` 与 `ip_conflict` 的 `detail.client_names`。新增管理端「联动异常」全局页面（`#/linkage`，导航「联动异常」）：按待处理/已忽略/已恢复/全部查看、忽略/恢复/重新检查、重新对账及对象深链；设备「资产与地址」与资产详情异常列表同步提供忽略操作。
- **软删除与身份合并清理**：对账时释放已删除（含历史软删除/合并源）设备的活跃关联与地址绑定，并清空旧幽灵残留；快照/遥测上传若解析到已停用设备返回 410，停止写入幽灵数据。人工合并时把人工确认的资产关联与手工地址绑定迁移到目标设备（记录 `merged_from`），自动关联释放后按目标数据重建；撤销合并时迁回并清除来源标记、重建双方观测绑定。硬删除设备时同步清理其地址绑定、资产关联与设备级异常。
- 新增/扩展字段：`device_ip_bindings.adapter`、`virtual`、`merged_from` 与 `device_asset_links.merged_from`；设备实体 `current_ips`/`history_ips` 与 IPAM 地址 `link` 增加 `adapter`、`virtual`。
- 服务端版本提升至 2.2.1。

## 2026-12-22

### 设备 / 资产 / IP 三系统联动（2.2.0）
- 新增联动数据层（`linkage` 模块）：`device_asset_links`（设备-资产关联，区分主机与部件，记录来源、置信度、状态与证据）、`device_ip_bindings`（设备-地址绑定，记录 MAC、证据来源与首次/最近观测时间）、`linkage_anomalies`（联动异常）。首次启动自动回填旧 `component_asset_links`、`client_assets` 与 `asset_code_override` 的确认关系，并立即执行一次对账。
- 实时观测：设备快照与遥测上报时写入地址绑定（`source=agent`，超过 7 天未观测自动标记过期）；资产同步与 IP 扫描完成后自动触发对账，另提供 `POST /api/admin/linkage/reconcile` 人工对账与每 5 分钟定时对账。
- 自动匹配与异常检测：设备硬件序列号唯一且精确命中在用资产时生成「建议」关联（占用或占位序列号不参与匹配，人工确认优先且不被对账覆盖）；资产缺失、序列号不一致、使用人不一致与同 IP 多设备观测会生成联动异常，未再检出时自动关闭。
- 三端 360 视图：设备详情新增「资产与地址」标签（主机资产、部件数量、候选资产、当前/历史 IP、联动异常与确认/解除/重新对账操作）；资产查询新增「关联设备 / 当前 IP / 在线」列，资产详情新增「设备与网络」；IP 台账地址行的关联设备列改用后端绑定摘要（设备、在线状态、资产使用人/编码、证据来源与时间），保留前端回退。
- 顶栏新增全局搜索（`GET /api/admin/search`），按设备、资产与 IP 分组返回并支持直达深链：`#/devices?client_id=…&tab=…`、`#/assets?tab=query&asset_id=…`、`#/ipam?tab=addresses&search=…`。
- 新增接口：`GET /api/admin/entities/device/{client_id}`、`GET /api/admin/entities/asset/{epandian_id}`、`GET /api/admin/search`、`GET /api/admin/linkage/anomalies`、`POST /api/admin/linkage/reconcile`、`POST|DELETE /api/admin/linkage/device-asset`、`POST|DELETE /api/admin/linkage/device-address`；现有资产列表/详情与 IPAM 地址列表响应分别追加 `linkage` / `link` 字段；旧部件确认/解除接口同步投影到新关联表。
- 子系统总览与指标新增联动异常数、已匹配设备数；服务端版本提升至 2.2.0。

## 2026-12-22

### 四大子系统架构与内置资产系统（2.1.0）
- 服务端统一承载四大子系统：桌面运维系统、资产系统、IP 管理系统、网络管理系统（待开发）。新增 `GET /api/admin/subsystems` 汇总各子系统状态与关键指标；管理端新增「子系统总览」页，侧边导航按四大子系统分组，并提供网络管理系统占位页（待开发）。
- 原独立的 Python「易盘点 IT 资产系统」（epandian-assets）以 Rust 原生模块并入服务端：复用同一 SQLite 数据库与管理端鉴权，不再保留独立资产服务、桥接或反向代理；原项目目录保留供回退。
- 同步引擎接入易盘点开放平台：令牌缓存与 `code=19` 刷新重试，资产与分类分页完整性与编号唯一校验，仅保留 `dataStatus=0` 且属于 IT 根分类及其后代的资产；人员 OpenID 查询带本地缓存；空结果或上游异常时保留现有台账并记录失败批次；同步后更新 `sync_presence` 与成功批次号，定时计划按 Asia/Shanghai 计算（每天/每周）。
- 管理端「资产系统」页面：资产大屏（4 项核心指标 + 6 项分布排行，60 秒刷新）、资产查询（关键词防抖与分类/品牌/资产/设备状态/部门/位置目录筛选、详情抽屉、批次保护分页）、部件关联（保留整机与显示器候选核对、人工确认与解除关联）、同步设置（同步计划、同步记录、立即同步与只读接口说明）。
- 新增数据表 `it_assets`、`it_asset_sync_runs`、`it_asset_settings`、`it_asset_person_cache`；新增 `/api/admin/it-assets/*` 与 `/api/v1/it-assets/*`（dashboard、stats、filters、assets、assets/{id}）接口；原 `/api/admin/assets/components*` 与 `source-status`/`source-sync` 改为进程内调用，不再依赖外部资产服务。
- 服务端配置以 `FURNACE_EPANDIAN_APP_ID`、`FURNACE_EPANDIAN_APP_SECRET`、`FURNACE_IT_ROOT_CATEGORY_CODE`（默认 `C0100`）、`FURNACE_PERSON_LOOKUP_URL` 替换旧的 `FURNACE_ASSET_API_URL` / `FURNACE_ASSET_API_KEY`。
- 服务端版本提升至 2.1.0。

## 2026-12-22

### 内置 IP 地址管理（IPAM）
- 原独立的 Python IP 地址管理系统以 Rust 原生模块并入服务端，数据直接存放于 furnace SQLite（`ipam_*` 表），统一单一语言与部署架构，不再保留独立服务、桥接或反向代理。
- 新增管理端「IP 管理」页面（总览、网段管理、IP 地址、探测中心、容量与策略）：网段与地址增删改查、状态管理、冲突检测、批量状态调整、CSV 导入导出、子网计算器、容量阈值与使用率告警。
- 探测中心支持立即/异步探测与定时计划：按 ARP → ICMP → 常用 TCP 端口 → 邻居表顺序识别在线主机与 MAC，在线且原状态为「可用」的地址自动标记为「已分配」；探测任务与结果持久化并提供接口查询。
- 服务端镜像补充 `iputils-arping` 与 `iproute2`，Compose 为 `furnace-server` 授予 `NET_RAW`、`NET_ADMIN` 并改用宿主机网络，保证 ARP/邻居表探测在物理网段可用。
- 新增 `/api/admin/ipam/*` 接口（22 条，沿用管理端鉴权与审计）；服务端版本提升至 2.0.8。

## 2026-12-18

### 采集准确性与覆盖
- 磁盘健康详情在设备驱动不暴露完整 SMART 时，补充读取 Windows 存储可靠性计数器；保留 SMART 原值，并提供温度、磨损、通电时间和未修正错误等可用指标。
- 将磁盘温度采样接入 agnet 遥测，并扩展 LibreHardwareMonitor 温度源兼容；按传感器名称筛选 CPU/GPU，避免把机箱温度当作处理器温度。
- 设备详情展示硬件分项采集状态和磁盘健康数据缺失提示，区分未采集、采集失败和硬件/控制器未提供数据。
- agnet 发布版本提升至 2.0.7；仅自动更新策略开启的探针会按策略更新。

## 2026-12-13

### 桌面运维 2.0.0
- 产品主界面统一调整为桌面运维中心：终端状态、告警与事件、终端运维工作台、agnet 管理和终端身份整理均为独立页面入口。
- 新增运维健康汇总 API：`GET /api/v1/operations/summary` 提供在线节点、告警、待执行任务及 0–100 健康评分。
- 批量运维任务扩展为白名单动作：立即采集、检查更新、延迟重启服务、网络测试、只读诊断信息和服务状态；不提供远程任意命令执行。
- 新增软件基线管理：定义必须安装或禁止安装的软件名称，用于后续合规检查，不会自动变更终端软件。
- agnet 心跳失败采用受限退避重试，网络测试结果和诊断结果会回传至任务记录。

### P2 运维中心（1.0.25）
- 新增设备分组、成员管理、管理操作审计和数据保留策略设置。
- 新增软件资产汇总，按各设备最新快照统计程序版本和安装覆盖数量。
- 新增批量 agnet 运维队列：立即采集、检查更新、延迟重启服务，并回报任务结果。
- 新增告警确认接口；事件、告警、任务和保留策略均保留服务端记录。
- P2 服务端与 agnet 必须配套升级，旧版 agnet 不会领取运维任务。

### 告警与事件中心
- 新增离线、磁盘空间和连续 Ping 失败告警；告警触发与恢复都会写入事件中心。
- agnet 管理支持设置离线时长、磁盘剩余百分比和连续 Ping 失败阈值。
- 新增全局事件中心，汇总当前告警与设备事件；设备事件页显示 agnet 最近上报的错误。
- 部署目标：10.100.20.51（Docker Compose）。
- 部署构建受服务器 Docker 镜像站认证失败阻塞；原有服务保持健康，待修复镜像站或 Docker Hub 连通性后重试。

## 2026-12-11

### agnet 安装与更新
- 安装和新版自动更新优先使用服务端缓存的 Windows agnet，缓存不可用时回退到 GitHub 或配置的加速站。
- 服务端和客户端校验程序文件 SHA-256，缓存目录限制访问权限。
- 修复 agnet 密钥访问缓存时返回 401 的问题。
- Windows agnet 静态链接运行库，发布流程检查动态 VC 运行库依赖，降低因缺少 DLL 导致的启动失败风险。
- 安装或启动失败时输出服务状态和近期系统事件，方便排查。

### 网络统计
- 增加设备总在线率，以及按天、周、月查看的时段在线率和流量统计。
- agnet 主动检测服务器、默认网关和 news.qq.com，上报 Ping 连通率与延迟。
- 增加统计汇总卡片和趋势折线图；三个 Ping 目标以不同颜色区分，可切换延迟和连通率。
- 图表适应页面宽度，每 30 秒刷新；缺失数据时折线断开。

### 服务器清理
- 清理历史构建目录、旧镜像标签和明确属于炉大师的构建缓存。
- 保留当前部署、近期回滚镜像和数据库备份；清理后服务健康，数据库完整性检查通过。

### 待验证
- 缺少运行库的故障电脑需重新运行安装命令，确认新版 agnet 能否成功启动服务。

## 2026-12-10
- 新增玻璃效果主题并设为默认，调整背景和字体配色。
- 增加显卡使用率、温度和电池功率采集。
- 修复活动网络接口流量上报。
- 设备识别排除“以太网 2”“WLAN 2”等编号网卡。
- 序列号移至设备详情独立页面；疑似重复设备支持标记为非重复。

## 2026-12-09
- 优化设备身份识别，支持审查、合并和撤销合并重复设备。
- 改进 Dashboard 和设备详情展示。
- 增加 GitHub 加速站设置，支持 agnet 下载安装。
- 改进 Windows agnet 服务迁移、更新及密钥重复使用流程。
