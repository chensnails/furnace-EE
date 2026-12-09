import { useCallback, useEffect, useRef, useState } from "react";
import type { BenchOptions, BenchRecord, HardwareInfo, SerialInfo } from "./lib/api";
import { api } from "./lib/api";
import { errText } from "./lib/format";
import { BENCH_ORDER } from "./lib/metrics";
import SideNav, { type Tab } from "./components/SideNav";
import { ToastProvider, useToast } from "./components/Toast";
import type { UiBenchOptions } from "./components/BenchOptionsPanel";
import HomePage from "./pages/HomePage";
import DetailPage from "./pages/DetailPage";
import SerialsPage from "./pages/SerialsPage";
import BenchPage from "./pages/BenchPage";
import ResultPage from "./pages/ResultPage";
import HistoryPage from "./pages/HistoryPage";
import AboutPage from "./pages/AboutPage";

type Page =
  | { name: Tab }
  | { name: "bench" }
  | { name: "result"; record: BenchRecord; from: "bench" | "history" | "home"; saveError?: string | null };

interface BenchRun {
  options: BenchOptions | null;
  token: number;
  /** 刷新后接回的,不是这个界面开始的 */
  resume: boolean;
  startedAt: number;
}

// 开始跑分时把选项和开始时刻记进 sessionStorage:界面刷新后接回进行中的跑分,用它画大项顺序、接着算已用时间
const SESSION_KEY = "furnace.bench";

function rememberBench(options: BenchOptions, startedAt: number) {
  try {
    sessionStorage.setItem(SESSION_KEY, JSON.stringify({ options, startedAt }));
  } catch {
    // 存不了只是接回时少点信息
  }
}

function recallBench(): { options: BenchOptions; startedAt: number } | null {
  try {
    const raw = sessionStorage.getItem(SESSION_KEY);
    return raw ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
}

export default function App() {
  return (
    <ToastProvider>
      <Shell />
    </ToastProvider>
  );
}

function Shell() {
  const toast = useToast();
  const [page, setPage] = useState<Page>({ name: "home" });

  const [info, setInfo] = useState<HardwareInfo | null>(null);
  const [infoError, setInfoError] = useState<string | null>(null);
  const [serials, setSerials] = useState<SerialInfo | null>(null);
  const [serialError, setSerialError] = useState<string | null>(null);
  const [serialsLoading, setSerialsLoading] = useState(false);
  const [history, setHistory] = useState<BenchRecord[] | null>(null);
  const [historyError, setHistoryError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const [opts, setOpts] = useState<UiBenchOptions>({
    categories: BENCH_ORDER,
    diskRoot: null,
    sizeMb: 1024,
    gpuIndex: null,
  });
  // 跑分前检查是异步的,开始时读最新选项,不用点按钮那一刻闭包里的旧值
  const optsRef = useRef(opts);
  useEffect(() => {
    optsRef.current = opts;
  });
  const [bench, setBench] = useState<BenchRun | null>(null);
  const [locked, setLocked] = useState(false);

  const loadInfo = useCallback(() => {
    setInfoError(null);
    return api
      .getHardwareInfo()
      .then(setInfo)
      .catch((e) => {
        setInfoError(errText(e));
        return null;
      });
  }, []);

  const loadSerials = useCallback(() => {
    setSerialError(null);
    setSerialsLoading(true);
    return api
      .getSerialInfo()
      .then(setSerials)
      .catch((e) => {
        setSerialError(errText(e));
        return null;
      })
      .finally(() => setSerialsLoading(false));
  }, []);

  const refreshAll = useCallback(async () => {
    if (refreshing) return;
    setRefreshing(true);
    try {
      await Promise.all([loadInfo(), loadSerials()]);
      toast({ text: "已重新采集并刷新" });
    } finally {
      setRefreshing(false);
    }
  }, [loadInfo, loadSerials, refreshing, toast]);

  const loadHistory = useCallback(() => {
    setHistoryError(null);
    api
      .listHistory()
      .then(setHistory)
      .catch((e) => setHistoryError(errText(e)));
  }, []);

  useEffect(() => {
    loadInfo();
    loadSerials();
    loadHistory();
  }, [loadInfo, loadSerials, loadHistory]);

  // 界面启动(含刷新)时问一次后端:还在跑就直接进跑分页接着收进度,锁住导航
  useEffect(() => {
    let alive = true;
    api
      .benchStatus()
      .then(({ running }) => {
        if (!alive || !running) return;
        const saved = recallBench();
        setBench(
          (b) =>
            b ?? { options: saved?.options ?? null, token: Date.now(), resume: true, startedAt: saved?.startedAt ?? Date.now() },
        );
        setLocked(true);
        setPage({ name: "bench" });
      })
      // 查不到就当没在跑
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  function startBench() {
    const o = optsRef.current;
    const options: BenchOptions = {
      categories: o.categories,
      disk_dir: o.diskRoot,
      disk_size_mb: o.sizeMb,
      gpu_index: o.gpuIndex,
      quick: false,
    };
    const now = Date.now();
    rememberBench(options, now);
    setBench({ options, token: now, resume: false, startedAt: now });
    setLocked(true);
    setPage({ name: "bench" });
  }

  function navigate(t: Tab) {
    if (locked) return;
    if (t === "history") loadHistory();
    setPage({ name: t });
  }

  const activeTab: Tab | null =
    page.name === "bench"
      ? "home"
      : page.name === "result"
        ? page.from === "history"
          ? "history"
          : "home"
        : page.name;

  const latest = history?.[0] ?? null;

  return (
    <div className="flex h-full">
      <SideNav
        active={activeTab}
        locked={locked}
        onNavigate={navigate}
        onRefresh={() => void refreshAll()}
        refreshing={refreshing}
      />
      <div className="flex min-w-0 flex-1 flex-col">
        <main className="forge-glow min-w-0 flex-1 overflow-x-hidden overflow-y-auto">
        {page.name === "home" && (
          <HomePage
            info={info}
            infoError={infoError}
            onRetryInfo={loadInfo}
            latest={latest}
            opts={opts}
            setOpts={setOpts}
            onStart={startBench}
            onOpenResult={(record) => setPage({ name: "result", record, from: "home" })}
            onOpenDetail={() => navigate("detail")}
            onOpenSerials={() => navigate("serials")}
          />
        )}
        {page.name === "detail" && <DetailPage info={info} infoError={infoError} onRetryInfo={loadInfo} />}
        {page.name === "serials" && (
          <SerialsPage
            info={serials}
            error={serialError}
            loading={serialsLoading}
            onReload={loadSerials}
          />
        )}
        {page.name === "bench" && bench && (
          <BenchPage
            options={bench.options}
            token={bench.token}
            resume={bench.resume}
            startedAt={bench.startedAt}
            onFinished={(record, saveError) => {
              setLocked(false);
              // 没存进历史就不往列表里加,免得看着像已保存;结果页会提示先导出
              if (saveError == null) {
                // 列表之前没读成功就整份重读(顺带清掉错误提示),读成功过就直接插到最前
                if (history == null) loadHistory();
                else {
                  setHistoryError(null);
                  setHistory((h) => [record, ...(h ?? []).filter((x) => x.id !== record.id)]);
                }
              }
              setPage({ name: "result", record, from: "bench", saveError });
            }}
            onCancelled={() => {
              setLocked(false);
              setPage({ name: "home" });
              toast({ text: "已取消,测试文件已清理" });
            }}
            onFailed={() => setLocked(false)}
            onLost={() => {
              setLocked(false);
              loadHistory();
              setPage({ name: "home" });
              toast({ text: "跑分在界面刷新期间已经结束,跑完的结果可以在历史记录里查看" });
            }}
            onExit={() => setPage({ name: "home" })}
          />
        )}
        {page.name === "result" && (
          <ResultPage
            key={page.record.id}
            record={page.record}
            saveError={page.saveError}
            back={
              page.from === "history"
                ? { label: "返回历史记录", onClick: () => navigate("history") }
                : page.from === "home"
                  ? { label: "返回总览", onClick: () => navigate("home") }
                  : undefined
            }
          />
        )}
        {page.name === "history" && (
          <HistoryPage
            records={history}
            error={historyError}
            onReload={loadHistory}
            onOpen={(record) => setPage({ name: "result", record, from: "history" })}
            onDelete={async (id) => {
              await api.deleteHistory(id);
              setHistory((h) => (h ?? []).filter((x) => x.id !== id));
            }}
            onGoHome={() => navigate("home")}
          />
        )}
        {page.name === "about" && <AboutPage />}
        </main>
      </div>
    </div>
  );
}
