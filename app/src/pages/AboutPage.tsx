import { useEffect, useState } from "react";
import type { AppInfo, UpdateInfo } from "../lib/api";
import { api } from "../lib/api";
import { errText } from "../lib/format";
import { FlameMark, IconCheck, IconFolder, IconLink } from "../components/Icons";
import { useToast } from "../components/Toast";

const PRINCIPLES: [string, string][] = [
  ["本机优先", "不连接官方云服务，数据仅保存在本机或你指定的服务器"],
  ["即装即用", "支持便携版和安装版，不安装后台服务或驱动"],
  ["即开即用", "打开程序即完成本机信息采集，从托盘退出后即停止"],
  ["按需提权", "启动时请求管理员权限；拒绝后仍以普通权限运行，仅少数指标缺失"],
];

export default function AboutPage() {
  const toast = useToast();
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const [autostart, setAutostart] = useState<boolean | null>(null);
  const [savingAutostart, setSavingAutostart] = useState(false);

  useEffect(() => {
    let alive = true;
    api
      .appInfo()
      .then((i) => alive && setInfo(i))
      .catch((e) => alive && toast({ text: `读取版本信息失败:${errText(e)}`, tone: "error" }));
    api.autostartEnabled().then((value) => alive && setAutostart(value)).catch(() => {});
    return () => {
      alive = false;
    };
  }, [toast]);

  async function checkForUpdate() {
    setChecking(true);
    try {
      const result = await api.checkUpdate();
      setUpdate(result);
      if (!result.update_available) {
        toast({ text: "已是最新版本" });
      }
    } catch (e) {
      toast({ text: `检查更新失败:${errText(e)}`, tone: "error" });
    } finally {
      setChecking(false);
    }
  }

  async function toggleAutostart() {
    if (autostart === null) return;
    setSavingAutostart(true);
    try { setAutostart(await api.setAutostart(!autostart)); }
    catch (e) { toast({ text: `修改登录启动失败：${errText(e)}`, tone: "error" }); }
    finally { setSavingAutostart(false); }
  }

  async function downloadUpdate() {
    setChecking(true);
    try {
      await api.prepareUpdate();
      toast({ text: "更新已校验，正在退出并启动新版本…" });
      await api.installUpdate();
    } catch (e) {
      toast({ text: `下载更新失败:${errText(e)}`, tone: "error" });
    } finally { setChecking(false); }
  }

  // 显示时去掉协议头;后端还没返回时先用固定地址
  const repoText = (info?.repository ?? "https://github.com/chensnails/furnace-EE").replace(/^https?:\/\//, "");

  return (
    <div className="page-in mx-auto flex w-full max-w-[600px] flex-col items-center px-6 pt-8 pb-10 text-center">
      <div className="flex h-[76px] w-[76px] items-center justify-center rounded-2xl border border-ash-800 bg-ash-900 shadow-[inset_0_-16px_28px_-14px_rgba(255,106,26,0.5)]">
        <FlameMark className="h-11 w-11" />
      </div>
      <h1 className="mt-4 text-[26px] font-bold tracking-[0.12em]">炉大师</h1>
      <div className="num mt-1 text-[13px] text-hint">版本 {info?.version ?? "…"} · {info?.edition === "installed" ? "安装版" : "便携版"}</div>

      <div className="mt-5 w-full rounded-md border border-ash-800 bg-ash-900 px-4 py-3 text-left">
        <div className="flex items-center gap-3">
          <div className="min-w-0 flex-1">
            <div className="font-semibold">版本更新</div>
            <div className="mt-0.5 text-[13px] text-ash-400">
              {update
                ? `当前 ${update.current_version} · 最新 ${update.latest_version}`
                : "更新源：GitHub Releases"}
            </div>
          </div>
          {update?.update_available ? (
            <button
              onClick={downloadUpdate}
              disabled={checking}
              className="shrink-0 rounded border border-ember/60 px-3 py-1.5 text-[13px] text-ember transition-colors hover:bg-ember/10"
            >
              {checking ? "正在更新…" : "一键更新"}
            </button>
          ) : (
            <button
              disabled={checking}
              onClick={checkForUpdate}
              className="shrink-0 rounded border border-ash-700 px-3 py-1.5 text-[13px] text-ash-400 transition-colors hover:border-ember hover:text-ember disabled:cursor-not-allowed disabled:text-hint"
            >
              {checking ? "检查中…" : "检查更新"}
            </button>
          )}
        </div>
        <p className="mt-2 text-xs leading-relaxed text-hint">
          {update?.update_available
            ? `发现新版本 ${update.asset_name ?? ""}。点击后下载并校验，退出当前程序并启动新版本。`
            : "检查 GitHub Releases，发现新版本后可一键更新。"}
        </p>
      </div>

      {info?.edition === "installed" && <div className="mt-3 w-full rounded-md border border-ash-800 bg-ash-900 px-4 py-3 text-left">
        <div className="flex items-center gap-3">
          <div className="min-w-0 flex-1"><div className="font-semibold">登录 Windows 时启动</div><div className="mt-0.5 text-[13px] text-ash-400">静默启动并驻留托盘，以普通权限运行</div></div>
          <button disabled={autostart === null || savingAutostart} aria-pressed={autostart ?? false} onClick={toggleAutostart} className="shrink-0 rounded border border-ash-700 px-3 py-1.5 text-[13px] text-ash-400 hover:text-ember disabled:opacity-50">{autostart === null ? "读取中…" : autostart ? "已开启" : "已关闭"}</button>
        </div>
      </div>}

      <div className="mt-3 w-full rounded-md border border-ash-800 bg-ash-900 px-4 py-3 text-left">
        <div className="flex items-center gap-3">
          <div className="min-w-0 flex-1">
            <div className="font-semibold">运行权限</div>
            <div className="mt-0.5 text-[13px] text-ash-400">
              {info?.elevated
                ? "管理员权限：可读取 SATA 硬盘 SMART 等受限项"
                : "普通权限：SATA 健康等少数指标读不到，其余功能正常"}
            </div>
          </div>
        </div>
        <p className="mt-2 text-xs leading-relaxed text-hint">
          {info?.elevated
            ? "启动时会请求一次管理员授权；在系统弹窗点“否”也不会影响使用，程序会以普通权限继续运行。"
            : "本次未获得管理员授权。需要读取 SATA 健康数据时，重启程序并在系统弹窗中点“是”。"}
        </p>
      </div>

      <p className="mt-4 text-[15px] text-ash-400">开源、无广告的电脑配置查看、跑分与内网资产上报工具</p>
      <p className="mt-2 text-[13px] text-hint">
        基于 <span className="num text-ash-400">eternity4719/furnace</span> 二次开发
      </p>

      <button
        onClick={() =>
          api.openRepository().catch((e) => toast({ text: `打开浏览器失败:${errText(e)}`, tone: "error" }))
        }
        className="group mt-5 flex items-center gap-2 rounded-md border border-ash-800 bg-ash-900 px-4 py-2 transition-colors hover:border-ember"
      >
        <IconLink className="h-4 w-4 text-ember" />
        <span className="num text-ink underline decoration-ash-600 underline-offset-4 group-hover:text-ember group-hover:decoration-ember">
          {repoText}
        </span>
        <span className="text-xs text-hint">在浏览器中打开</span>
      </button>

      <ul className="mt-6 grid w-full grid-cols-2 gap-x-6 gap-y-4 text-left">
        {PRINCIPLES.map(([title, desc]) => (
          <li key={title} className="flex gap-2.5">
            <span className="mt-[3px] flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-ember/15 text-ember">
              <IconCheck className="h-3 w-3" />
            </span>
            <div className="min-w-0">
              <div className="font-semibold">{title}</div>
              <div className="text-[13px] text-ash-400">{desc}</div>
            </div>
          </li>
        ))}
      </ul>

      <dl className="mt-8 w-full divide-y divide-ash-800 rounded-md border border-ash-800 bg-ash-900 text-left">
        <div className="flex items-center gap-4 px-4 py-3">
          <dt className="w-16 shrink-0 text-[13px] text-ash-400">数据位置</dt>
          <dd className="num selectable min-w-0 flex-1 text-[13px] break-all">
            {info ? (info.data_dir ?? "未知") : "…"}
          </dd>
          <button
            disabled={!info?.data_dir}
            onClick={() =>
              api.openDataDir().catch((e) => toast({ text: `打开文件夹失败:${errText(e)}`, tone: "error" }))
            }
            className="flex shrink-0 items-center gap-1.5 rounded border border-ash-700 px-2.5 py-1 text-[13px] text-ash-400 transition-colors hover:border-ember hover:text-ember disabled:cursor-not-allowed disabled:text-hint disabled:hover:border-ash-700"
          >
            <IconFolder className="h-4 w-4" />
            打开文件夹
          </button>
        </div>
        <div className="flex items-center gap-4 px-4 py-3">
          <dt className="w-16 shrink-0 text-[13px] text-ash-400">许可证</dt>
          <dd className="text-[13px]">MIT</dd>
        </div>
        <div className="flex items-center gap-4 px-4 py-3">
          <dt className="w-16 shrink-0 text-[13px] text-ash-400">测试方法</dt>
          <dd className="text-[13px]">
            测试方法说明见项目主页的 <span className="num text-ink">docs/benchmarks.md</span>
          </dd>
        </div>
      </dl>
    </div>
  );
}
