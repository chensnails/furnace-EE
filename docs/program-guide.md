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
- **IP 管理系统**：网段与地址台账（关联设备列显示绑定设备、在线状态、资产使用人与证据来源，并标注虚拟网卡）、ARP/Ping/TCP 探测、容量阈值与告警
- **联动异常**：全局异常列表（`#/linkage`）按待处理/已忽略/已恢复/全部查看，支持忽略已知噪声、恢复检查、重新对账与对象深链；虚拟/隧道网卡（Hyper-V/WSL、VMware、VirtualBox、VPN 等）的地址不参与 IP 冲突判定，外接 USB 网卡等真实网卡仍正常检测。外接网卡换插到另一台设备时，同一 MAC 只保留最近观测设备为活跃绑定；多台设备在 2 小时内同时观测到同一物理 MAC 会提示 `shared_mac` 供核对克隆镜像或快速换插。软删除/合并源设备的残留关联在对账时释放，已停用设备继续上报会被拒绝；人工合并会迁移手工资产关联与地址绑定，撤销时迁回。
- **顶栏全局搜索**：按设备、资产与 IP 分组返回，选择后跳转到对应实体视图
- **网络管理系统**（`#/nms`，v2.3.0 已交付 P0+P1）：
  - **总览**：纳管网元（启用/停用）、在线设备（离线/未知）、物理端口在线数与 Down 数、活动告警（严重/警告/已确认）、高利用率端口 Top 6、最近轮询设备与活动告警列表；指标卡可点击跳转对应标签。
  - **设备**：按名称/管理 IP/厂商/型号/位置搜索并按状态、类型筛选；支持新增设备、编辑、批量导入（每行 `名称,管理IP[,类型[,位置]]`，最多 200 行并逐行反馈跳过原因）、软删除与立即轮询。新增/编辑弹窗可填写地址与凭证后执行「探测设备」，读取 SNMP 系统组并识别厂商、型号与设备类型（华为、华三、思科、锐捷、中兴、飞塔、TP-Link、MikroTik、Aruba、HPE、Dell、Netgear、Juniper、Ubiquiti、Brocade、Net-SNMP 等），识别结果可一键填入表单并人工修正；编辑时清空凭证可解除绑定。
  - **设备详情**（`#/nms/devices/<id>`）：概况展示设备台账、最近轮询/成功时间、连续失败次数、运行时长与 sysDescr/sysLocation/sysContact/sysObjectID，支持立即轮询与探测系统信息；「端口」表展示物理/虚拟接口（默认仅物理端口，可切换含虚拟）的状态、链路速率、入/出向 bps、利用率、本次间隔错包增量、MAC/MTU 与最近变化时间；「指标趋势」支持 1 小时 / 24 小时 / 7 天与单端口下钻，展示端口入/出向流量（Mbps）、入/出向错包与设备 CPU/内存/温度（私有 MIB 不支持时显示为空并给出说明）；「告警」展示该设备告警并可确认。
  - **告警中心**：按活动/已恢复/全部与严重/警告筛选网络告警，展示类型（设备失联、端口 Down、利用率过高、错包率过高）、对象、详情、首次/最近时间；活动告警支持填写确认备注，恢复由服务端在下次成功轮询或指标回落后自动完成。
  - **凭证**：维护 SNMP v2c 只读团体字，支持新增、改名、更换团体字、测试连通（输入一台设备地址读取系统信息）与删除；响应只返回掩码与引用设备数，`nms.key` 加密细节见第 5 节；被设备引用的凭证不可删除。
  - **设置**：全局默认轮询间隔（30–86400 秒，默认 300）、离线判定连续失败次数（默认 3）、端口利用率告警阈值（默认 80%）与持续窗口（默认 300 秒，0 为立即告警）、错包率告警阈值（默认 1% 且错包 ≥ 10 或报文 ≥ 100）。
  - **轮询与告警口径**：服务端启动 10 秒后首次扫描、此后每 15 秒挑选到期设备，单批最多 64 台、并发上限 16；每台设备按自身间隔或全局默认间隔轮询。首次采集只记录端口计数器基线不做差分；端口 Down 告警仅在「上次观测为 Up、本次非 Up」时触发，恢复 Up 自动关闭；利用率持续达到阈值并超过持续窗口才告警，回落后关闭；错包率按本次间隔的错包增量 ÷ 报文增量判定。设备失联为 `critical`，其余为 `warning`；活动告警按 `(device_id, kind, subject)` 唯一，重复触发只刷新最近时间与详情。设备软删除会关闭其全部活动告警。
  - **版本范围**：拓扑发现（LLDP/CDP/FDB）与 SSH 配置备份尚未实现（规划见 `docs/nms-development-plan.md` P2/P3）。当前仅支持 SNMP v2c 凭证。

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
| `FURNACE_NMS_METRICS_RETENTION_DAYS` | NMS 端口/设备指标采样保留天数，默认 `30`；`0` 表示不自动清理 |

敏感值应使用服务器环境变量或受限权限配置文件管理，不能提交到 Git，也不要粘贴到公开日志。服务以 host 网络运行（IP 探测需要二层 ARP/邻居表访问），默认监听 `0.0.0.0:8787`，可用数据卷内 `/data/furnace-server.json` 的 `bind` 字段调整；Web 页面与 API 由同一服务提供。服务自身提供 HTTP；需要 HTTPS 时在受信任网络边界设置 TLS 反向代理。

首次启动还会在数据库同目录生成 NMS 主密钥文件 `nms.key`（32 字节随机密钥，权限 0600），用于 AES-256-GCM 加密 SNMP 团体字；`nms.key` 与数据库分离保存，管理员令牌或密码变更不影响已有凭证。该文件丢失或损坏后已保存的凭证无法解密，需要重新录入；备份数据库时应同时备份 `nms.key`。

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
