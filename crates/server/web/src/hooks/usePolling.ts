import { useEffect, useRef } from 'react';

export interface PollingOptions {
  intervalMs?: number;
  maxIntervalMs?: number;
  enabled?: boolean;
  /** 页面不可见时暂停轮询，重新可见时立即补一次 */
  pauseWhenHidden?: boolean;
  /** 为轮询间隔加入随机抖动，避免多标签页在同一时刻集中请求后端 */
  jitter?: boolean;
}

/**
 * 通用轮询：任务返回 true 表示成功（恢复基础间隔），false 表示失败（指数退避）。
 * 组件卸载或禁用时自动清理定时器。
 */
export function usePolling(task: () => Promise<boolean>, options: PollingOptions = {}): void {
  const {
    intervalMs = 30_000,
    maxIntervalMs = 120_000,
    enabled = true,
    pauseWhenHidden = true,
    jitter = false,
  } = options;
  const taskRef = useRef(task);
  taskRef.current = task;

  useEffect(() => {
    if (!enabled) return undefined;
    let cancelled = false;
    let timer: number | undefined;
    const jitterMs = jitter ? Math.min(Math.round(intervalMs * 0.2), 5_000) : 0;
    const nextDelay = (base: number) =>
      base + (jitterMs > 0 ? Math.floor(Math.random() * jitterMs) : 0);
    let delay = nextDelay(intervalMs);

    const schedule = () => {
      if (cancelled) return;
      timer = window.setTimeout(run, delay);
    };
    const run = async () => {
      if (cancelled) return;
      if (pauseWhenHidden && document.hidden) {
        schedule();
        return;
      }
      let ok = false;
      try { ok = await taskRef.current(); } catch { ok = false; }
      if (cancelled) return;
      delay = ok
        ? nextDelay(intervalMs)
        : Math.min(nextDelay(Math.max(delay, intervalMs) * 2), maxIntervalMs);
      schedule();
    };
    const onVisible = () => {
      if (cancelled || document.hidden) return;
      window.clearTimeout(timer);
      delay = nextDelay(intervalMs);
      void run();
    };
    document.addEventListener('visibilitychange', onVisible);
    schedule();
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, [enabled, intervalMs, maxIntervalMs, pauseWhenHidden]);
}
