# Docker 部署收集端详细教程

本文从零开始，在一台内网服务器上用 Docker Compose 部署炉大师收集端（`furnace-server`），包括启动、读取凭据、分发客户端配置、备份升级和排障。全程只需要一条 `docker compose up` 命令即可运行，不需要手工写配置文件。

> 安全提醒：收集端只应部署在可信内网，不要把 8787 端口直接暴露到公网。需要跨不可信网络访问时，请在最前面加 HTTPS 反向代理（见第 8 节）。

## 1. 环境准备

服务器要求：

| 项目 | 要求 |
| --- | --- |
| 操作系统 | 任意能运行 Docker 的 Linux（Debian/Ubuntu/CentOS 均可） |
| Docker | 20.10 及以上，含 Compose V2（`docker compose` 子命令） |
| 内存 | 构建阶段建议 ≥ 4 GB，运行阶段约 100 MB |
| 磁盘 | 镜像和构建缓存约 3–5 GB，数据量极小（每台设备每天约几 MB） |
| 网络 | 首次构建需访问 Docker Hub 和 crates.io 拉取依赖；客户端需能访问服务器 IP 和端口 |

确认环境：

```bash
docker --version
docker compose version
```

如果提示 `docker compose` 不存在，请安装 Compose V2 插件（Ubuntu/Debian：`apt install docker-compose-plugin`），不要使用已废弃的 `docker-compose` V1。

## 2. 获取代码

在服务器上克隆仓库（或把仓库打包上传后解压）：

```bash
git clone https://github.com/chensnails/furnace-EE.git
cd furnace
```

只需关注 `docker/` 目录：

```
docker/
├── Dockerfile      # 多阶段构建：rust:1.100-slim 编译 → debian:bookworm-slim 运行
├── compose.yaml    # 服务定义、端口、环境变量、数据卷
└── .env.example    # 可选的环境变量示例
```

## 3. 启动服务

在仓库根目录执行：

```bash
docker compose -f docker/compose.yaml up -d --build
```

- `--build` 会先在容器内编译 Rust 服务端，首次构建约 5–15 分钟（取决于网络和 CPU），之后改代码再构建会快很多。
- `-d` 让容器在后台运行，并设置 `restart: unless-stopped`，服务器重启后自动拉起。

查看启动日志：

```bash
docker compose -f docker/compose.yaml logs furnace-server
```

首次启动日志中会打印**客户端上传令牌**、**管理端用户名和密码**，请立刻记录下来。日志示例：

```
收集端已启动 http://0.0.0.0:8787
客户端上传令牌：<64 位随机字符串>
管理端账号：admin / <随机密码>
```

## 4. 读取凭据与配置文件

所有配置和数据库都在容器内 `/data` 目录（对应命名卷 `furnace-data`）：

| 文件 | 作用 |
| --- | --- |
| `/data/furnace-server.json` | 唯一配置来源：监听地址、数据库路径、上传令牌、管理端用户名和密码 |
| `/data/furnace-upload.json` | 自动生成的客户端上传配置，分发时要改掉里面的 `127.0.0.1` |
| `/data/furnace-server.db` | SQLite 数据库（`-wal`、`-shm` 为 WAL 配套文件，备份时一并处理） |

查看完整配置：

```bash
docker compose -f docker/compose.yaml exec furnace-server cat /data/furnace-server.json
```

把客户端配置复制到宿主机，稍后分发给各台电脑：

```bash
docker compose -f docker/compose.yaml cp furnace-server:/data/furnace-upload.json ./furnace-upload.json
```

如果错过了启动日志，凭据都能从 `furnace-server.json` 的 `token`、`admin_user`、`admin_password` 字段重新读到。

## 5. 访问 Dashboard

浏览器打开 `http://服务器内网IP:8787/`，用管理端账号密码登录，可以查看：

- 设备清单与在线状态：支持搜索，采用虚拟滚动，千台设备下仍只渲染视口附近卡片；顶部指标卡汇总设备总数、在线数与快照版本
- 每台设备的最新完整配置快照
- 按序列号比对的“零部件更换”记录（更换类型、旧序列号 → 新序列号、检测时间）
- CPU / 内存实时遥测：指标卡配仪表条，趋势图带面积填充与网格线，更易读

健康检查接口（无需登录）：

```bash
curl http://服务器内网IP:8787/api/health
```

返回 200 即表示服务正常。

## 6. 配置客户端

1. 把上一步取出的 `furnace-upload.json` 放到每台电脑的 `furnace-clinet.exe` 同目录。
2. 把 `server_url` 中的 `127.0.0.1` 改成服务器内网地址：

```json
{
  "server_url": "http://192.168.1.20:8787",
  "token": "与服务端一致的 64 位上传令牌"
}
```

3. 双击 `furnace-clinet.exe`。程序打开后会自动上传一次完整硬件与序列号清单，之后每 30 秒上报一次遥测，每 6 小时重新上传一次完整清单。客户端关于页会显示上传状态。

说明：

- 配置文件只在缺失时生成，令牌或地址变更后需要手动修改或重新分发，服务端不会自动同步到已经发出的文件。
- 未配置或配置不完整时客户端不会上传；令牌不匹配时服务端会拒绝。
- 程序也会在 `%LOCALAPPDATA%\FurnaceAgent` 下查找同名配置文件作为兜底。

## 7. 环境变量（可选）

默认不需要任何环境变量，全部自动生成。需要固定端口、令牌或密码时，在仓库根目录把 `docker/.env.example` 复制为 `.env` 并取消对应注释（Compose 从执行目录读取 `.env`，本文命令都在仓库根目录执行）：

```bash
cp docker/.env.example .env
# 编辑 .env：
# FURNACE_SERVER_TOKEN=至少 16 个字符、不含空白的令牌
# FURNACE_ADMIN_USER=admin
# FURNACE_ADMIN_PASSWORD=至少 8 个字符
# FURNACE_BIND=0.0.0.0
# FURNACE_PORT=8787
```

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `FURNACE_BIND` | `0.0.0.0` | 宿主机监听地址。只允许本机访问时设为 `127.0.0.1`（通常配合反向代理） |
| `FURNACE_PORT` | `8787` | 宿主机端口，容器内始终是 8787 |
| `FURNACE_SERVER_TOKEN` | 自动生成 | 客户端上传令牌，16–256 个字符，不含空白；留空则使用 `furnace-server.json` 中的值 |
| `FURNACE_ADMIN_USER` | `admin` | Dashboard 登录用户名，不能含空白或冒号 |
| `FURNACE_ADMIN_PASSWORD` | 自动生成 | Dashboard 登录密码，至少 8 个字符 |

修改 `.env` 后需要重建容器使环境变量生效：

```bash
docker compose -f docker/compose.yaml up -d
```

注意：环境变量只覆盖读取时的配置，不会改写已有的 `furnace-upload.json`。覆盖令牌后，请重新生成或手工修改客户端配置文件（令牌字段改为新令牌），否则老客户端会被拒绝。

## 8. 内网加固与 HTTPS 反向代理

部署要求：

- 只在可信内网使用，防火墙只放行需要的来源网段，例如使用 `ufw`：

```bash
sudo ufw allow from 192.168.1.0/24 to any port 8787 proto tcp
```

- 跨不可信网络访问时，在前面加一层 HTTPS 反向代理，收集端本身不直接暴露。Nginx 示例（证书请用内网 CA 或自签并分发信任）：

```nginx
server {
    listen 443 ssl;
    server_name furnace.internal;

    ssl_certificate     /etc/ssl/furnace/fullchain.pem;
    ssl_certificate_key /etc/ssl/furnace/privkey.pem;

    client_max_body_size 32m;

    location / {
        proxy_pass http://127.0.0.1:8787;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

使用反向代理时把 `FURNACE_BIND` 改为 `127.0.0.1`，并把客户端 `server_url` 改为 `https://furnace.internal`（不带端口）。

地址和令牌属于敏感信息：`furnace-upload.json`、`furnace-server.json`、数据库、`.env` 都不要提交到 Git 或外发；仓库的 `.gitignore` 已默认忽略这些文件。

## 9. 数据备份与恢复

数据都在命名卷 `furnace-data` 里（Compose 会加上项目名前缀，例如 `furnace_furnace-data`，用 `docker volume ls` 确认）。

推荐停服后整卷备份，或使用 SQLite 在线备份：

```bash
# 方式一：停服后直接打包卷内容
docker compose -f docker/compose.yaml stop
docker run --rm -v furnace_furnace-data:/data -v "$PWD":/backup alpine \
  tar czf /backup/furnace-data-$(date +%F).tar.gz -C /data .
docker compose -f docker/compose.yaml start

# 方式二：不停服，用 sqlite3 在线备份（数据库一致，不含配置文件）
docker compose -f docker/compose.yaml exec furnace-server \
  sqlite3 /data/furnace-server.db ".backup /data/backup.db"
docker compose -f docker/compose.yaml cp furnace-server:/data/backup.db ./backup.db
```

恢复时停服、把备份写回卷内、再启动。不要只复制 `.db` 而遗漏 `-wal` / `-shm` 文件，否则可能丢失最近的写入。

## 10. 升级与卸载

管理端顶栏会检查 GitHub Releases 的最新版本。v0.1.8 起服务端不再分发 Linux 二进制，也不在容器内替换 `/data/furnace-server`：发现新版本后，在服务器部署目录执行下面的 Compose 命令，从源码重建镜像并重启容器。数据卷不受影响；每次容器启动时 entrypoint 都会把镜像内置二进制同步到 `/data/furnace-server`。

手工源码升级（数据卷保留）仍然可用：

```bash
git pull
docker compose -f docker/compose.yaml up -d --build
```

查看状态与资源占用：

```bash
docker compose -f docker/compose.yaml ps
docker stats --no-stream
```

卸载容器但保留数据：

```bash
docker compose -f docker/compose.yaml down
```

彻底删除（会清理数据卷，不可恢复，先做好备份）：

```bash
docker compose -f docker/compose.yaml down -v
```

## 11. 常见问题

**构建卡在下载依赖或很慢**

首次构建需要拉取 Rust 镜像并从 crates.io 下载依赖。可以配置 Docker 镜像加速和 Rust 依赖缓存（如 `~/.cargo/config.toml` 中的 registry 镜像）；重复构建时 BuildKit 会复用缓存层。

**容器反复重启 / 查看日志全是权限错误**

数据卷由容器内 `furnace` 用户（UID 10001）写入。若卷是用 root 预先创建的文件挂载（bind mount），请 `chown -R 10001:10001` 该目录；使用默认命名卷不会遇到该问题。

**端口被占用**

`bind: address already in use` 时，改 `.env` 中的 `FURNACE_PORT`（如 `8788`），客户端 `server_url` 跟着改。

**Dashboard 登录 401**

账号密码以 `furnace-server.json` 为准。用环境变量覆盖过密码、改过 `.env` 却忘了 `up -d` 重建容器，都会导致旧凭据继续生效。

**客户端上传 401 / 403**

客户端令牌与服务端不一致。核对 `furnace-upload.json` 的 `token` 与 `furnace-server.json` 的 `token`；服务端覆盖令牌后需要重新分发客户端配置。

**改了静态页面没生效**

Dashboard 的 HTML/CSS/JS 编译进服务端二进制，改源码后必须 `up -d --build` 重建镜像，单纯重启容器不会更新；服务端版本升级同样使用 Compose 重建。

**时间显示不对**

采集时间统一以 UTC 带时区格式传输，Dashboard 会按浏览器所在时区转换为本地时间显示，容器时区设置不影响图表和记录时间。
