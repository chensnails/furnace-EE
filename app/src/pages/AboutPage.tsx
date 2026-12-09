import { useEffect, useState } from "react";
import type { AppInfo } from "../lib/api";
import { api } from "../lib/api";
import { errText } from "../lib/format";
import { FlameMark, IconCheck, IconFolder } from "../components/Icons";
import { useToast } from "../components/Toast";

const PRINCIPLES: [string, string][] = [
  ["纯离线", "不联网、不读取服务器配置、不上传设备信息"],
  ["绿色便携", "单文件运行，可放在 U 盘中使用"],
  ["关闭即退出", "不驻留托盘，不设置开机自启"],
  ["按需提权", "启动时请求管理员权限；拒绝后仍可使用"],
];

export default function AboutPage() {
  const toast = useToast();
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => {
    let alive = true;
    api.appInfo().then((value) => alive && setInfo(value))
      .catch((error) => alive && toast({ text: `读取版本信息失败:${errText(error)}`, tone: "error" }));
    return () => { alive = false; };
  }, [toast]);
  return (
    <div className="page-in mx-auto flex w-full max-w-[600px] flex-col items-center px-6 pt-8 pb-10 text-center">
      <div className="flex h-[76px] w-[76px] items-center justify-center rounded-2xl border border-ash-800 bg-ash-900 shadow-[inset_0_-16px_28px_-14px_rgba(255,106,26,0.5)]"><FlameMark className="h-11 w-11" /></div>
      <h1 className="mt-4 text-[26px] font-bold tracking-[0.12em]">炉大师</h1>
      <div className="num mt-1 text-[13px] text-hint">版本 {info?.version ?? "…"} · 离线便携版</div>
      <div className="mt-5 w-full rounded-md border border-ash-800 bg-ash-900 px-4 py-3 text-left">
        <div className="font-semibold">运行权限</div>
        <p className="mt-2 text-xs leading-relaxed text-hint">{info?.elevated ? "当前以管理员权限运行，可读取需要提权的硬件信息。" : "当前以普通权限运行，部分硬件信息可能无法读取。"}</p>
      </div>
      <p className="mt-4 text-[15px] text-ash-400">开源、无广告的离线电脑配置查看与跑分工具</p>
      <ul className="mt-6 grid w-full grid-cols-2 gap-x-6 gap-y-4 text-left">
        {PRINCIPLES.map(([title, desc]) => <li key={title} className="flex gap-2.5"><span className="mt-[3px] flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-ember/15 text-ember"><IconCheck className="h-3 w-3" /></span><div><div className="font-semibold">{title}</div><div className="text-[13px] text-ash-400">{desc}</div></div></li>)}
      </ul>
      <div className="mt-8 flex w-full items-center gap-4 rounded-md border border-ash-800 bg-ash-900 px-4 py-3 text-left">
        <span className="text-[13px] text-ash-400">历史记录</span>
        <span className="num selectable min-w-0 flex-1 break-all text-[13px]">{info?.data_dir ?? "未知"}</span>
        <button disabled={!info?.data_dir} onClick={() => api.openDataDir().catch((error) => toast({ text: `打开文件夹失败:${errText(error)}`, tone: "error" }))} className="flex items-center gap-1 rounded border border-ash-700 px-2 py-1 text-[13px] text-ash-400"><IconFolder className="h-4 w-4" />打开</button>
      </div>
    </div>
  );
}
