import type { ReactNode } from "react";
import type { HardwareInfo } from "../lib/api";
import { buildOverview, type OverviewKind } from "../lib/overview";
import CopyAllButton from "./CopyAllButton";
import {
  IconAudio,
  IconBattery,
  IconBoard,
  IconCpu,
  IconDisk,
  IconDisplay,
  IconGpu,
  IconMemory,
  IconNet,
  IconOs,
  IconPc,
} from "./Icons";

const ICONS: Record<OverviewKind, ReactNode> = {
  computer: <IconPc />,
  cpu: <IconCpu />,
  board: <IconBoard />,
  memory: <IconMemory />,
  gpu: <IconGpu />,
  disk: <IconDisk />,
  display: <IconDisplay />,
  net: <IconNet />,
  audio: <IconAudio />,
  os: <IconOs />,
  battery: <IconBattery />,
};

const ROW = "grid grid-cols-[104px_minmax(0,1fr)] items-baseline gap-4 px-5";

interface Props {
  info: HardwareInfo;
  onOpenDetail: () => void;
}

/** 首页配置单:一行一个硬件,一屏看完 */
export default function ConfigSheet({ info, onOpenDetail }: Props) {
  const rows = buildOverview(info);
  return (
    <section className="overflow-hidden rounded-md border border-ash-800 bg-ash-900">
      <header className="flex items-center gap-3 border-b border-ash-800 px-5 py-2.5">
        <h2 className="text-[16px] font-semibold">配置总览</h2>
        <span className="num min-w-0 truncate text-xs text-hint">
          采集于 {info.collected_at} · 用时 {info.elapsed_ms} ms
        </span>
        <button className="ml-auto shrink-0 text-[13px] text-ash-400 hover:text-ember" onClick={onOpenDetail}>
          查看详细参数 →
        </button>
        <CopyAllButton info={info} />
      </header>
      <ul>
        {rows.map((r, i) => {
          // 同类的第二行起不再重复写类别名,看起来是一组
          const repeat = i > 0 && rows[i - 1].kind === r.kind;
          return (
            <li
              key={r.key}
              className={`${ROW} py-3 transition-colors hover:bg-ash-850 ${
                repeat ? "" : i > 0 ? "border-t border-ash-800" : ""
              }`}
            >
              <div className="flex items-center gap-2 self-center text-ash-400">
                {!repeat && (
                  <>
                    <span className="h-4 w-4 shrink-0 text-ember">{ICONS[r.kind]}</span>
                    <span className="text-[13px]">{r.label}</span>
                  </>
                )}
              </div>
              <div className="flex min-w-0 items-baseline gap-3">
                <div className="selectable min-w-0 flex-1 leading-relaxed">
                  <span className="text-[14.5px] font-semibold text-ink">{r.main}</span>
                  {r.tag && (
                    <span className="ml-2 rounded border border-ember/50 px-1.5 py-px align-[1px] text-xs text-ember">
                      {r.tag}
                    </span>
                  )}
                  {r.params.map((p, j) => (
                    <span key={j} className="text-ash-400">
                      <span className="mx-2 text-hint">·</span>
                      {p}
                    </span>
                  ))}
                  {r.error && (
                    <span className="text-fail">
                      <span className="mx-2">·</span>读取失败:{r.error}
                    </span>
                  )}
                </div>
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

export function ConfigSheetSkeleton() {
  return (
    <section className="overflow-hidden rounded-md border border-ash-800 bg-ash-900">
      <div className="border-b border-ash-800 px-5 py-3">
        <div className="h-4 w-24 rounded bg-ash-800" />
      </div>
      {[70, 55, 60, 50, 65, 45, 58, 40, 52].map((w, i) => (
        <div key={i} className={`${ROW} py-3 ${i > 0 ? "border-t border-ash-800" : ""}`}>
          <div className="h-3.5 w-14 rounded bg-ash-800" />
          <div className="h-3.5 rounded bg-ash-800" style={{ width: `${w}%` }} />
        </div>
      ))}
    </section>
  );
}
