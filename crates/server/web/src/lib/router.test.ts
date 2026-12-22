import { describe, expect, it } from 'vitest';
import { parseRoute, routeHref } from './router';

describe('hash 路由解析', () => {
  it('空 hash 默认进入设备页', () => {
    expect(parseRoute('')).toMatchObject({ page: 'devices', deviceId: '', tab: '', unknown: '' });
  });

  it('兼容旧版 #events 并映射到告警页', () => {
    expect(parseRoute('#events')).toMatchObject({ page: 'alerts', unknown: '' });
  });

  it('未知页面记录 unknown 供调用方兜底', () => {
    const route = parseRoute('#/nope');
    expect(route.unknown).toBe('nope');
    expect(route.page).toBe('devices');
  });

  it('支持设备与详情标签深链', () => {
    const route = parseRoute('#/devices/client%2F1?tab=hardware');
    expect(route).toMatchObject({ page: 'devices', deviceId: 'client/1', tab: 'hardware' });
  });

  it('默认详情标签为概况，且非设备页忽略设备段', () => {
    expect(parseRoute('#/devices/abc').tab).toBe('overview');
    expect(parseRoute('#/alerts/abc').deviceId).toBe('');
  });

  it('routeHref 省略默认值与 all 参数', () => {
    expect(routeHref('devices')).toBe('#/devices');
    expect(routeHref('devices', { deviceId: 'a b', tab: 'overview' })).toBe('#/devices/a%20b');
    expect(routeHref('devices', { deviceId: 'a', tab: 'hardware' })).toBe('#/devices/a?tab=hardware');
    expect(routeHref('devices', { deviceId: 'a', params: { q: 'laptop', status: 'online', tab: 'network' } })).toBe('#/devices/a?q=laptop&status=online');
    expect(routeHref('devices', { params: { status: 'all', q: 'x' } })).toBe('#/devices?q=x');
  });

  it('解析 URL 查询参数为对象', () => {
    const route = parseRoute('#/devices?status=online&q=abc');
    expect(route.params).toEqual({ status: 'online', q: 'abc' });
  });

  it('识别四大子系统页面与网络管理占位页', () => {
    expect(parseRoute('#/subsystems')).toMatchObject({ page: 'subsystems', unknown: '' });
    expect(parseRoute('#/assets?tab=query')).toMatchObject({ page: 'assets', params: { tab: 'query' } });
    expect(parseRoute('#/ipam')).toMatchObject({ page: 'ipam', unknown: '' });
    expect(parseRoute('#/nms')).toMatchObject({ page: 'nms', unknown: '' });
  });
});
