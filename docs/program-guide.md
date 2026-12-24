# Furnace EE 程序说明

## 1. 项目概览

Furnace EE 是一套终端资产与运维管理程序，当前由三个产品组件组成；服务端与 Web 管理界面统一承载桌面运维、资产、IP 管理与网络管理四大子系统：

1. **Furnace Windows 桌面客户端**：离线读取本机硬件配置、序列号并执行本地跑分，不连接服务端。
2. **Furnace agnet**：后台探针服务，持续采集终端硬件、遥测、网络与运行状态，并与服务端通信。
3. **Furnace 服务端与 Web 管理界面**：接收探针上报，保存设备快照、遥测、事件与关联数据；提供设备管理、告警、运维、资产核对和 API 管理。

当前产品版本以工作区 `Cargo.toml` 为准。Windows agnet 为当前维护的平台；Linux/macOS 探针构建属于历史版本，暂停更新。

## 2. 组件和代码结构

| 路径 | 职责 |
| --- | --- |
| `crates/hwinfo` | 跨平台硬件、系统与序列号信息模型及采集实现 |
| `crates/protocol` | 桌面端/探针与服务端共享的数据结构、版本号和序列号差异计算 |
| `crates/probe` | 无界面 agnet，服务安装、采集循环、遥测与更新 |
| `crates/server` | Axum HTTP 服务、SQLite 存储、认证、告警、内置资产系统、IP 管理、网络管理（SNMP 轮询与告警）、子系统总览及静态 Web 文件 |
| `crates/server/web` | React + TypeScript + Ant Design Web 管理界面 |
| `crates/server/static/ant` | Web 前端生产构建产物，由服务器提供 |
| `crates/cli` | 命令行相关入口和工具 |
| `crates/bench` | 硬件基准测试实现 |
| `app/src-tauri` | Windows 桌面客户端的 Tauri 外壳 |
| `docker` | 服务端容器、Compose 与入口脚本 |
| `docs` | API、探针、部署和开发文档 |

服务端使用 Rust、Tokio、Axum 和 SQLite；浏览器管理界面使用 React、TypeScript、Vite 与 Ant Design。硬件采集和上报共享 `furnace-protocol` 模型，避免客户端与服务器使用不同的数据字段定义。

## 3. 数据流

```text
Windows 终端
  └─ agnet 采集硬件快照、序列号、CPU/内存/GPU/磁盘/网络遥测
       ├─ POST /api/upload       → 服务端记录快照与部件序列号变化
       ├─ POST /api/telemetry    → 服务端记录遥测和网络连通观察
       ├─ POST /api/probe/policy → 读取密钥对应的更新策略
       └─ POST /api/probe/tasks  → 获取并执行服务端批量任务
                                     ↓
                               SQLite 持久化
                                     ↓
                      Web 管理界面和版本化只读 API
```

- 设备身份优先基于稳定的 agnet 编号；序列号用于识别部件更换和辅助资产匹配。
- IP 地址和 MAC 地址是网络属性，会变化或随机化，不作为可靠的单独设备身份。
- 资产系统与 IP 管理系统均为服务端内置模块，共享同一 SQLite 数据库与管理端鉴权；易盘点同步凭据由服务端持有，不会发送到浏览器。整机与部件序列号准确匹配可关联，模糊匹配仅作为候选供管理员核对。
- 桌面运维、资产与 IP 三系统通过联动层（`linkage` 模块）打通：设备快照/遥测写入地址观测，资产同步与 IP 扫描后自动对账，统一维护设备-资产关联、设备-地址绑定与联动异常；顶栏全局搜索与深链（`#/devices?client_id=…`、`#/assets?tab=query&asset_id=…`、`#/ipam?tab=addresses&search=…`）可从任一实体跳转到其他系统的对应视图。虚拟网卡绑定保留观测但不参与 IP 冲突判定，联动异常可在全局「联动异常」页或设备/资产视图中忽略与恢复。网络管理提供 `#/nms?tab=overview|devices|alerts|credentials|settings` 工作台与 `#/nms/devices/<id>?tab=overview|interfaces|metrics|alerts` 设备详情深链。
- 网络设备由服务端通过纯 Rust SNMP v2c 客户端主动轮询（UDP 161，GET / GETNEXT / GETBULK，超时 3 秒重试 2 次），不需要在交换机/路由器上安装任何客户端；终端 agnet 数据继续走既有上报通道，两类数据在页面中分别归属桌面运维与网络管理。
- 采集不到或当前平台不支持的指标保持空值，并通过采集异常或字段缺失表达；不要把空值解释为零。
- 离线便携桌面客户端不会上报数据、检查更新或驻留后台。

## 4. Web 页面功能

侧边导航按四大子系统分组，并提供「子系统总览」汇总各子系统状态与指标：

- **子系统总览**：桌面运维、资产、IP 管理与网络管理的状态、关键指标与入口
- **桌面运维系统**：设备（列表、搜索筛选、资源压力值、设备全屏详情；详情含「资产与地址」联动视图，可手动检索资产台账关联主机资产；「软件」页按「已安装程序」与「商店应用（AppX）」分开展示，探针设备可点「立即刷新软件清单」下发 `collect` 任务并等待刷新）、告警（活动告警、确认与恢复、历史）、运维（批量 agnet 任务、分组与标签、软件基线、告警/保留策略和审计）、节点（agnet 安装密钥、更新策略与下载代理；采集覆盖与诊断中展示版本覆盖、设备采集情况与「更新检查」状态，异常版本计数含更新异常）、身份（疑似重复设备复核与合并/撤销）、接口（独立 API 令牌管理与使用说明）
- **资产系统**：资产大屏（核心指标与六项分布排行）、资产查询（关键词与分类/品牌/状态/部门/位置筛选、关联设备/当前 IP/在线列、详情抽屉含「设备与网络」、批次保护分页）、部件关联（整机及显示器序列号匹配、人工确认与解除关联）、同步设置（每日/每周计划、同步记录、立即同步与接口说明）
- **IP 管理系统**：网段与地址台账（关联设备列显示绑定设备、在线状态、资产使用人与证据来源，并标注虚拟网卡；IP 地址旁的定位图标可直接跳转到 `#/nms?tab=access&q=<IP>` 查看该地址的接入交换机与端口）、ARP/Ping/TCP 探测、容量阈值与告警
- **联动异常**：全局异常列表（`#/linkage`）按待处理/已忽略/已恢复/全部查看，支持忽略已知噪声、恢复检查、重新对账与对象深链；虚拟/隧道网卡（Hyper-V/WSL、VMware、VirtualBox、VPN 等）的地址不参与 IP 冲突判定，外接 USB 网卡等真实网卡仍正常检测。外接网卡换插到另一台设备时，同一 MAC 只保留最近观测设备为活跃绑定；多台设备在 2 小时内同时观测到同一物理 MAC 会提示 `shared_mac` 供核对克隆镜像或快速换插。软删除/合并源设备的残留关联在对账时释放，已停用设备继续上报会被拒绝；人工合并会迁移手工资产关联与地址绑定，撤销时迁回。
- **顶栏全局搜索**：按设备、资产与 IP 分组返回，选择后跳转到对应实体视图
- **网络管理系统**（`#/nms`，v2.4.0 起为 LibreNMS 集成模式，v2.5.0 增加终端接入定位，v2.5.1 增加使用人关联，v2.6.0 增加统一告警与资产对账）：
  - **分工**：复用现有 LibreNMS 采集与告警引擎（SNMP 轮询、RRD 趋势、LLDP 发现、FDB 地址表、告警规则与 Trap/Syslog），Furnace 仅通过只读 API 同步快照，保留资产台账 / IPAM / 终端绑定关联、统一中文门户、权限审计与深链跳转；不重复实现 SNMP 凭证、本地采样与告警判定。
  - **总览**：同步设备（在线/离线/已关联资产）、物理端口（Up/Down）、LLDP 活动链路与活动告警（含本地已确认）、终端接入定位概览（FDB 学习 MAC 数、已识别终端、已关联使用人 MAC 数与定位覆盖率）；展示同步状态、服务端统计、Down 物理端口 Top 8、最近同步设备与活动告警，并提供「立即同步」入口。
  - **设备**：按名称/管理 IP/主机名/序列号/厂商/资产编码搜索并按状态、类型、资产关联筛选；展示厂商型号、位置、资产关联（序列号/管理地址/系统名自动匹配或人工关联）、IPAM 备注、端口 Down 数与活动告警；每行提供设备详情与 LibreNMS 深链。列表为只读快照，不可直接增删改设备。
  - **设备详情**（`#/nms/devices/<id>`）：概况展示同步的系统信息、资产与 IPAM 关联、运行时长，支持人工关联/解除资产（覆盖自动匹配）；「端口」表展示物理/虚拟接口状态、链路速率、按需从 LibreNMS 读取并缓存 60 秒的实时速率/利用率/错包增量与 MAC/VLAN；「接入终端」按端口反查 FDB 学习到的终端与身份线索；「LLDP 链路」展示本机链路；「指标趋势」提供 LibreNMS 图表与端口视图深链；「告警」展示该设备告警并可本地确认。
  - **接入定位**：按终端 IP、MAC（冒号/横线/无分隔任意格式）、主机名、使用人姓名/工号/部门或资产线索查询「这台电脑从哪台交换机上线、归谁使用」，展示使用人（部门/资产编码与「人工确认/自动建议/IPAM 登记/多使用人候选/未匹配」标签）、接入设备、端口、VLAN、速率、状态、端口学习 MAC 数、证据链（终端网卡绑定 / IPAM 地址台账 / 资产使用人 / LibreNMS FDB）与置信度（终端 agent 95、人工 92、IPAM 90、仅 FDB 70；Down 端口 −15、非物理端口 −20、多端口 −5、端口学习 MAC 超过 50 按扇出最多再 −20，区间 30–99），并提供 LibreNMS 端口深链。同一 MAC 多端口时按置信度与端口扇出选最佳接入端口（`primary=true`），默认只显示最佳匹配，可勾选「显示全部 N 条候选端口」；匹配不到使用人时显示「未匹配」，匹配不到 FDB 时提示核对 IP/MAC 或立即同步。支持 `#/nms?tab=access&q=...` 深链；完整数据来源、关联方式与异常处理见 `docs/nms-development-plan.md` 第 3 章。
  - **告警中心**：按活动/已确认/已恢复/全部与严重/警告筛选 LibreNMS 告警，展示设备、规则、级别、详情与发生时间；本地确认仅记录知悉状态与备注，不会关闭 LibreNMS 告警，恢复与关闭以 LibreNMS 为准。
  - **告警与对账**（`#/nms?tab=reconcile`，v2.6.0）：四个子视图——「统一告警」合并网络设备告警与终端代理告警，按来源/状态/关键词筛选并分别调用各自确认入口（仅本地知悉）；「Down 端口」按活动 LLDP 链路中断、曾有 FDB 学习、空闲预留三级降噪，默认折叠未插线空口并展示按设备聚合；「资产对账」列出未关联资产（标注序列号缺失、疑似非网络设备与按资产名/IP 的候选资产）及人工覆盖、重复关联、序列号不一致差异；「高利用率端口」按需从 LibreNMS 实时读取上联与高扇出端口速率（复用 60 秒缓存），按阈值展示 TopN，不轮询全部端口。
  - **链路**：展示 LibreNMS 发现的 LLDP/CDP 链路，支持按设备筛选与两端设备深链；对端未纳入 LibreNMS 时仅显示主机名与端口。
  - **接入设置**：配置 LibreNMS 根地址（如 `http://10.100.20.51:8000`）、快照同步周期（60–3600 秒，默认 300）与只读 API 令牌；支持「测试连接」与「立即同步」，展示令牌掩码、同步状态、错误原因及服务端版本/设备/端口/传感器统计。令牌使用 `nms.key` 加密保存，接口不回显明文。
  - **同步与口径**：调度器启动 15 秒后首次同步，此后按周期同步；自动资产关联优先 `it_assets.serial_no` 精确匹配，其次资产名称包含管理 IP 或系统名，再从 `ipam_addresses.notes` 补 IPAM 备注，人工关联置 `asset_override=1` 不被同步覆盖；FDB 快照在单次同步事务内全量替换，LibreNMS 旧版无该端点时降级为空。升级时检测到 v2.3.0 旧架构（含 `credential_id`/`deleted_at`）自动清理旧凭证/采样/告警表并迁移，重复启动不清空同步缓存。
  - **版本范围**：LLDP 链路、FDB 与 RRD 趋势由 LibreNMS 提供；拓扑可视化与配置备份路线见 `docs/nms-development-plan.md`。

独立 API 令牌只显示一次；撤销后立即失效。完整 endpoint 和协议说明见 [API 说明](api-reference.md)。

## 5. 服务端配置

服务端首次运行会在数据目录生成 `furnace-server.json`、SQLite 数据库及缺省管理凭据。Docker 部署通过环境变量覆盖配置：

| 环境变量 | 用途 |
| --- | --- |
| `FURNACE_SERVER_TOKEN` | 兼容探针/服务端集成使用的服务令牌 |
| `FURNACE_ADMIN_USER` | Web 管理员用户名 |
| `FURNACE_ADMIN_PASSWORD` | Web 管理员密码 |
| `FURNACE_EPANDIAN_APP_ID` | 易盘点（内置资产系统）App ID，可选；未配置时保留本地台账只读展示 |
| `FURNACE_EPANDIAN_APP_SECRET` | 易盘点 App Secret，与 App ID 同时配置，仅传给服务端 |
| `FURNACE_IT_ROOT_CATEGORY_CODE` | 资产归属的 IT 根分类编码，默认 `C0100` |
| `FURNACE_PERSON_LOOKUP_URL` | 人员 OpenID 查询服务地址，可选 |
| `FURNACE_TELEMETRY_RETENTION_DAYS` | 遥测保留天数，默认 `90`；`0` 表示不自动清理 |
| `FURNACE_SNAPSHOT_RETENTION_DAYS` | 快照保留天数，默认 `365`；`0` 表示不自动清理 |
| `FURNACE_BACKUP_KEEP` | 自动备份保留份数，默认 `5`；`0` 表示关闭自动备份 |
| `FURNACE_BACKUP_DIR` | 自动备份目录，默认 `<数据库目录>/backups` |

敏感值应使用服务器环境变量或受限权限配置文件管理，不能提交到 Git，也不要粘贴到公开日志。服务以 host 网络运行（IP 探测需要二层 ARP/邻居表访问），默认监听 `0.0.0.0:8787`，可用数据卷内 `/data/furnace-server.json` 的 `bind` 字段调整；Web 页面与 API 由同一服务提供。服务自身提供 HTTP；需要 HTTPS 时在受信任网络边界设置 TLS 反向代理。

首次启动还会在数据库同目录生成 NMS 主密钥文件 `nms.key`（32 字节随机密钥，权限 0600），用于 AES-256-GCM 加密 LibreNMS 只读 API 令牌；`nms.key` 与数据库分离保存，管理员令牌或密码变更不影响已有配置。该文件丢失或损坏后已保存的令牌无法解密，需要重新录入；备份数据库时应同时备份 `nms.key`。

## 6. 部署和运行

需要安装 Git、Docker 与 Docker Compose：

```bash
git clone https://github.com/chensnails/furnace-EE.git
cd furnace-EE
docker compose -f docker/compose.yaml up -d --build
docker compose -f docker/compose.yaml ps
docker compose -f docker/compose.yaml logs furnace-server
```

打开 `http://<服务器地址>:8787/` 登录管理界面。首次部署请从服务端日志或数据卷内配置安全读取初始管理凭据，并随后设置受控密码。进入“节点/agnet管理”创建探针密钥并使用生成的安装命令安装终端服务。

更新：

```bash
git pull --ff-only
docker compose -f docker/compose.yaml up -d --build
docker compose -f docker/compose.yaml ps
```

SQLite 数据存放于 Compose 持久化卷 `/data`。备份示例：

```bash
docker compose -f docker/compose.yaml exec furnace-server \
  sqlite3 /data/furnace-server.db '.backup /data/furnace-backup.db'
docker compose -f docker/compose.yaml cp \
  furnace-server:/data/furnace-backup.db ./furnace-backup.db
```

更完整的首次部署、配置和排障步骤见 [Docker 部署说明](docker-deploy.md)。agnet安装、升级和平台限制见 [agnet 文档](probe.md)。

## 7. 本地开发与构建

### Web 前端

```powershell
pnpm --dir crates/server/web install --frozen-lockfile
pnpm --dir crates/server/web build
```

Vite 会把生产静态文件写入 `crates/server/static/ant`。前端修改需要重新构建静态文件，然后重新构建/部署服务端镜像，线上服务才会提供新资源。

### Rust 工作区

```powershell
cargo build --locked -p furnace-server
cargo test --workspace --locked
```

桌面客户端另需 Node/pnpm、Rust Tauri 与 Windows 构建工具；详细命令以根目录 README 和对应 crate 为准。当前 Docker 镜像由 `docker/Dockerfile` 从源码构建服务端二进制，并在运行阶段以非 root 用户启动。

### 健康检查

- `GET /api/health`：返回服务健康 JSON
- `GET /`：管理界面入口
- `GET /api/openapi.json`：版本化 API 的 OpenAPI 描述
- Compose 容器健康检查调用本机 `/api/health`

## 8. 数据与安全边界

- 服务令牌、管理员凭据、agnet密钥、API 令牌和易盘点凭据用途不同，应分别保管。
- API 令牌在数据库中存储摘要；探针密钥为支持再次查看安装命令而加密保存，密钥派生依赖服务端令牌。备份恢复时应同时保留数据库和服务端配置。
- 使用明文 HTTP 时，凭据和数据不会获得传输加密；跨不可信网络前应配置 HTTPS 反向代理。
- 删除或撤销、设备合并、资产确认和告警确认会写入相应状态；批量任务在 agnet 后续轮询时执行，不代表请求返回时任务已完成。
- 服务端每日维护任务（启动后约 60 秒首次执行，之后每 24 小时）：按保留期清理过期遥测与快照；每日生成一份 SQLite 一致性自动备份 `furnace-server-auto-YYYYMMDD-HHMMSS.db` 并由 `VACUUM INTO` 写入 `<数据库目录>/backups`，同日重启不重复备份，仅轮换保留最近 `FURNACE_BACKUP_KEEP` 份自动备份（默认 5 份）。手工/部署前命名的旧备份不在此范围，仍应定期异地保存并验证可恢复性。

## 9. 维护说明

- 修改协议字段时同步检查 `crates/protocol`、采集端序列化、服务端校验、数据库持久化、Web 映射和 API 文档。
- 旧版本 agnet 可能没有新字段，读取端必须对可选字段提供空值兼容。
- 新增接口时同时更新 `crates/server/src/api.rs` 中的路由、认证范围、错误处理、OpenAPI 内容和 [API 说明](api-reference.md)。
- 构建后检查 Web 静态入口引用的哈希文件都已随版本提交，避免线上引用过期资源。
