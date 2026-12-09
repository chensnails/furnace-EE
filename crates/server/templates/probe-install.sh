#!/usr/bin/env bash
set -euo pipefail

# Run as root so the token is passed to the probe through the environment,
# without exposing it in a sudo command line.
if [ "$(id -u)" -ne 0 ]; then
  echo '请以 root 运行，例如 sudo bash furnace-probe-install.sh。' >&2
  exit 1
fi
case "$(uname -s):$(uname -m)" in
  Linux:x86_64|Linux:amd64) target=x86_64-unknown-linux-gnu ;;
  Linux:aarch64|Linux:arm64) target=aarch64-unknown-linux-gnu ;;
  Darwin:x86_64) target=x86_64-apple-darwin ;;
  Darwin:arm64|Darwin:aarch64) target=aarch64-apple-darwin ;;
  *) echo "不支持的系统或架构：$(uname -s) $(uname -m)" >&2; exit 1 ;;
esac
for tool in curl sed; do command -v "$tool" >/dev/null || { echo "缺少工具：$tool" >&2; exit 1; }; done
server_url=${1:-${FURNACE_SERVER_URL:-}}
if [ -z "$server_url" ]; then read -r -p '服务器地址（例如 http://10.100.20.51:8787）：' server_url </dev/tty; fi
if [ -z "${FURNACE_PROBE_TOKEN:-}" ]; then
  read -r -s -p '上传令牌：' FURNACE_PROBE_TOKEN </dev/tty
  echo
fi
export FURNACE_PROBE_TOKEN
[ -n "$server_url" ] && [ -n "$FURNACE_PROBE_TOKEN" ] || { echo '服务器地址和令牌不能为空。' >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
api=https://api.github.com/repos/chensnails/furnace-EE/releases/latest
curl -fsSL --connect-timeout 15 "$api" -o "$tmp/release.json"
tag=$(sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$tmp/release.json" | head -n 1)
case "$tag" in v[0-9]*.[0-9]*.[0-9]*) ;; *) echo '无法识别 GitHub 最新发布版本。' >&2; exit 1 ;; esac
version=${tag#v}
case "$version" in *[!0-9.]*) echo '版本号格式无效。' >&2; exit 1 ;; esac
asset="furnace-agnet_${version}_${target}"
base="https://github.com/chensnails/furnace-EE/releases/download/$tag"
printf '检测到 %s，下载版本 %s…\n' "$target" "$version"
curl -fsSL --connect-timeout 15 "$base/$asset" -o "$tmp/$asset"
curl -fsSL --connect-timeout 15 "$base/SHA256SUMS.txt" -o "$tmp/SHA256SUMS.txt"
expected=$(sed -n "s/^\([a-fA-F0-9]\{64\}\)  $asset\$/\1/p" "$tmp/SHA256SUMS.txt")
[ "${#expected}" -eq 64 ] || { echo '发布文件缺少有效的 SHA-256 校验值。' >&2; exit 1; }
if command -v sha256sum >/dev/null; then actual=$(sha256sum "$tmp/$asset" | cut -d ' ' -f 1)
elif command -v shasum >/dev/null; then actual=$(shasum -a 256 "$tmp/$asset" | cut -d ' ' -f 1)
else echo '缺少 sha256sum 或 shasum。' >&2; exit 1; fi
[ "$actual" = "$expected" ] || { echo '探针校验失败，已停止安装。' >&2; exit 1; }
chmod 700 "$tmp/$asset"
"$tmp/$asset" install --server-url "$server_url"
