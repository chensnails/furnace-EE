import { useCallback, useEffect, useRef, useState } from 'react';
import { errorText, isAbortError } from '../lib/api';

export interface ResourceState<T> {
  data: T | null;
  loading: boolean;
  error: string;
  reload: () => void;
  setData: (next: T | null) => void;
}

/**
 * 通用异步加载：依赖变化自动取消上一次请求，提供 loading/error/reload。
 * loader 接收 AbortSignal，可用于 fetch 取消。
 */
export function useResource<T>(loader: (signal: AbortSignal) => Promise<T>, deps: unknown[], enabled = true): ResourceState<T> {
  const [data, setData] = useState<T | null>(null);
  const [loading, setLoading] = useState(enabled);
  const [error, setError] = useState('');
  const [token, setToken] = useState(0);
  const loaderRef = useRef(loader);
  loaderRef.current = loader;

  useEffect(() => {
    if (!enabled) { setLoading(false); return undefined; }
    const controller = new AbortController();
    setLoading(true);
    setError('');
    loaderRef.current(controller.signal)
      .then((result) => { if (!controller.signal.aborted) setData(result); })
      .catch((reason) => {
        if (controller.signal.aborted || isAbortError(reason)) return;
        setError(errorText(reason));
      })
      .finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, enabled, token]);

  const reload = useCallback(() => setToken((value) => value + 1), []);
  return { data, loading, error, reload, setData };
}
