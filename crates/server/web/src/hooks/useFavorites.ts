import { useCallback, useState } from 'react';
import { FAVORITES_KEY } from '../lib/constants';

function readFavorites(): Set<string> {
  try {
    const raw = localStorage.getItem(FAVORITES_KEY) || localStorage.getItem('furnace-semi.favorites') || '[]';
    const parsed = JSON.parse(raw);
    return new Set(Array.isArray(parsed) ? parsed : []);
  } catch {
    return new Set();
  }
}

export function useFavorites() {
  const [favorites, setFavorites] = useState<Set<string>>(readFavorites);
  const toggleFavorite = useCallback((id: string) => {
    setFavorites((previous) => {
      const next = new Set(previous);
      if (next.has(id)) next.delete(id); else next.add(id);
      try { localStorage.setItem(FAVORITES_KEY, JSON.stringify([...next])); } catch { /* 存储不可用时忽略 */ }
      return next;
    });
  }, []);
  return { favorites, toggleFavorite };
}
