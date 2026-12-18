import { useCallback } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { parseRoute, routeHref, type AppRoute, type PageKey, type RouteOptions } from '../lib/router';

/**
 * 基于 react-router 的 HashRouter 适配层：
 * 路由解析仍复用 lib/router 的纯函数，保证 URL 格式与历史书签兼容。
 */
export function useHashRoute() {
  const location = useLocation();
  const navigateTo = useNavigate();
  const route: AppRoute = parseRoute(`#${location.pathname}${location.search}`);
  const navigate = useCallback((page: PageKey, options: RouteOptions = {}, replace = false) => {
    const href = routeHref(page, options);
    navigateTo(href.slice(1), { replace });
  }, [navigateTo]);
  return { route, navigate };
}
