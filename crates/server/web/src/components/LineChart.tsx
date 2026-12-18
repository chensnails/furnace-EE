import React from 'react';
import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { Card, Typography } from 'antd';
import Empty from './Empty';
import SectionTitle from './SectionTitle';
import { chartTime, humanTime } from '../lib/format';

const { Text } = Typography;

const SERIES_COLORS = ['#6bbcff', '#a78bfa', '#51d0a3', '#ffb86b'];
// 除颜色外再用虚线纹理区分序列，避免仅依赖颜色辨识。
const SERIES_DASHES = [undefined, '8 5', '2 5', '12 4 2 4'];

function LineChartBase({ title, points = [], series, secondary = [], unit = '', secondaryUnit = '', color = '#6bbcff', max, empty }: any) {
  const [hover, setHover] = useState<any>(null);
  const [hiddenNames, setHiddenNames] = useState(() => new Set());
  const [zoom, setZoom] = useState(0);
  const [chartWidth, setChartWidth] = useState(800);
  const containerRef = useRef<any>(null);
  useLayoutEffect(() => {
    const element = containerRef.current;
    if (!element) return undefined;
    const measure = () => {
      const nextWidth = Math.max(320, Math.round(element.getBoundingClientRect().width || element.clientWidth || 800));
      setChartWidth((current) => current === nextWidth ? current : nextWidth);
    };
    measure();
    if (typeof ResizeObserver !== 'undefined') {
      const observer = new ResizeObserver(measure);
      observer.observe(element);
      return () => observer.disconnect();
    }
    window.addEventListener('resize', measure);
    return () => window.removeEventListener('resize', measure);
  }, []);
  const primaryList = useMemo(() => (series?.length ? series : [{ name: title, values: points, color }]), [series, title, points, color]);
  const rightList = useMemo(() => secondary.map((item) => ({ ...item, axis: 'right' })), [secondary]);
  // 时间缩放：每条序列都取最近 N 个采样；num=0 表示全部。
  const list = useMemo(() => {
    const all = [...primaryList, ...rightList];
    return zoom ? all.map((item) => ({ ...item, values: (item.values || []).slice(-zoom) })) : all;
  }, [primaryList, rightList, zoom]);
  const metrics = useMemo(() => list.map((line, index) => {
    const values = (line.values || []).filter((point) => point.value != null && point.value !== '').map((point) => Number(point.value)).filter(Number.isFinite);
    return {
      ...line,
      color: line.color || SERIES_COLORS[index % SERIES_COLORS.length],
      dash: line.dash ?? SERIES_DASHES[index % SERIES_DASHES.length],
      axis: line.axis === 'right' ? 'right' : 'left',
      lineUnit: line.axis === 'right' ? secondaryUnit : unit,
      latest: values.at(-1),
      min: values.length ? Math.min(...values) : 0,
      max: values.length ? Math.max(...values) : 0,
    };
  }), [list, secondaryUnit, unit]);
  const toggleSeries = (name) => setHiddenNames((previous) => {
    const next = new Set(previous);
    if (next.has(name)) next.delete(name); else next.add(name);
    return next;
  });
  const visibleSeries = list.map((line, index) => ({ line, index })).filter(({ line }) => !hiddenNames.has(line.name));
  const validPoint = (point) => point.value != null && point.value !== '' && Number.isFinite(Number(point.value));
  const merged = list.flatMap((item) => item.values || []).filter(validPoint);
  const leftValues = metrics.filter((item) => item.axis === 'left').flatMap((item) => (item.values || []).filter(validPoint).map((point) => Number(point.value)));
  const rightValues = metrics.filter((item) => item.axis === 'right').flatMap((item) => (item.values || []).filter(validPoint).map((point) => Number(point.value)));
  if (!merged.length) {
    return (
      <Card className="inner-card chart-card">
        <SectionTitle>{title}</SectionTitle>
        <Empty title={empty || '暂无数据'} />
      </Card>
    );
  }
  const capLeft = max || Math.max(1, ...leftValues);
  const capRight = Math.max(1, ...rightValues);
  const capOf = (axis) => (axis === 'right' ? capRight : capLeft);
  const width = chartWidth;
  const height = 212;
  const pad = 28;
  const plotBottom = height - pad - 20;
  const plotHeight = plotBottom - pad;
  const timestamp = (point) => point?.time ? new Date(point.time).getTime() : NaN;
  const times = list.flatMap((line) => (line.values || []).map(timestamp)).filter(Number.isFinite);
  const timeMin = times.length ? Math.min(...times) : NaN;
  const timeMax = times.length ? Math.max(...times) : NaN;
  const timed = Number.isFinite(timeMin) && timeMax > timeMin;
  const xAt = (point, index, length) => timed && Number.isFinite(timestamp(point))
    ? pad + (width - pad * 2) * (timestamp(point) - timeMin) / (timeMax - timeMin)
    : pad + (width - pad * 2) * (length < 2 ? 0.5 : index / (length - 1));
  const chartTimes = timed ? [timeMin, (timeMin + timeMax) / 2, timeMax].map((time) => new Date(time).toISOString()) : times.length ? [new Date(times[0]).toISOString()] : [];
  const sampleCount = Math.max(...list.map((line) => (line.values || []).length));
  const hoverX = hover == null ? null : pad + (width - pad * 2) * (timed ? hover.ratio : sampleCount < 2 ? 0.5 : hover.index / (sampleCount - 1));

  function updateHover(clientX) {
    const rect = containerRef.current?.getBoundingClientRect();
    if (!rect || !rect.width) return;
    const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    const index = Math.round(ratio * (sampleCount - 1));
    setHover({ index, ratio, percent: ratio * 100 });
  }
  function onPointerMove(event) {
    if (event.touches?.[0]) updateHover(event.touches[0].clientX);
    else updateHover(event.clientX);
  }
  const hoverRows = hover ? visibleSeries.map(({ line, index }) => {
    const point = timed ? (line.values || []).reduce((best, candidate) => Number.isFinite(timestamp(candidate)) && (!best || Math.abs(timestamp(candidate) - (timeMin + hover.ratio * (timeMax - timeMin))) < Math.abs(timestamp(best) - (timeMin + hover.ratio * (timeMax - timeMin)))) ? candidate : best, null) : line.values?.[hover.index];
    return { name: metrics[index].name, color: metrics[index].color, unit: metrics[index].lineUnit, value: point && validPoint(point) ? Number(point.value) : null, time: point?.time };
  }).filter((row) => row.value != null) : [];
  const hoverTime = hoverRows.find((row) => row.time)?.time;
  // 供读屏与无法使用悬停的用户展开查看：每行对应一次采样，列为各序列数值。
  const rowTimes = timed ? [...new Set(times)].sort((a, b) => a - b) : [];
  const dataRows = Array.from({ length: timed ? rowTimes.length : sampleCount }, (_, index) => {
    const time = timed ? new Date(rowTimes[index]).toISOString() : list.map((line) => line.values?.[index]?.time).find(Boolean);
    const values = list.map((line) => {
      const raw = (timed ? line.values?.find((point) => timestamp(point) === rowTimes[index]) : line.values?.[index])?.value;
      return raw == null || raw === '' ? null : Number(raw);
    });
    return { index, time, values };
  });

  return (
    <Card className="inner-card chart-card">
      <div className="chart-heading">
        <div>
          <SectionTitle>{title}</SectionTitle>
          <Text type="secondary">最新 {metrics.map((line) => `${line.name} ${line.latest == null ? '—' : `${line.latest.toFixed(1)}${line.lineUnit}`}`).join(' · ')}</Text>
        </div>
        <span className="chart-tools">
          <span className="chart-zoom" role="group" aria-label={`${title} 时间缩放`}>
            {([[0, '全部'], [60, '近 60'], [20, '近 20']] as [number, string][]).map(([value, label]) => (
              <button type="button" key={value} aria-pressed={zoom === value} onClick={() => setZoom(value)}>{label}</button>
            ))}
          </span>
          <span className="chart-legends">
          {metrics.map((line) => {
            const hidden = hiddenNames.has(line.name);
            return (
              <button
                type="button"
                className={`chart-legend${hidden ? ' is-hidden' : ''}`}
                key={line.name}
                aria-pressed={!hidden}
                title={hidden ? `显示 ${line.name}` : `隐藏 ${line.name}`}
                onClick={() => toggleSeries(line.name)}
              >
                <svg className="chart-legend-line" width="20" height="8" viewBox="0 0 20 8" aria-hidden="true">
                  <line x1="0" y1="4" x2="20" y2="4" stroke={line.color} strokeWidth="2.5" strokeDasharray={line.dash || undefined} />
                </svg>
                {line.name} {line.min.toFixed(1)}–{line.max.toFixed(1)}{line.lineUnit}
              </button>
            );
          })}
          </span>
        </span>
      </div>
      <div className="chart-canvas" ref={containerRef}>
        <svg
          className="line-chart"
          viewBox={`0 0 ${width} ${height}`}
          role="img"
          aria-label={`${title}，最新 ${metrics.map((line) => `${line.name} ${line.latest == null ? '—' : `${line.latest.toFixed(1)}${line.lineUnit}`}`).join('，')}`}
          onMouseMove={onPointerMove}
          onMouseLeave={() => setHover(null)}
          onTouchStart={onPointerMove}
          onTouchMove={onPointerMove}
          onTouchEnd={() => setHover(null)}
        >
          <defs>
            {metrics.map((line, index) => (
              <linearGradient id={`chart-fill-${index}`} key={line.name} x1="0" x2="0" y1="0" y2="1">
                <stop offset="0" stopColor={line.color} stopOpacity=".28" />
                <stop offset="1" stopColor={line.color} stopOpacity="0" />
              </linearGradient>
            ))}
          </defs>
          {[0, 0.25, 0.5, 0.75, 1].map((t) => (
            <g key={t}>
              <line x1={pad} x2={width - pad} y1={pad + plotHeight * t} y2={pad + plotHeight * t} />
              <text x="0" y={pad + plotHeight * t + 4}>{`${Math.round(capLeft * (1 - t))}${unit}`}</text>
              {rightValues.length > 0 && <text className="axis-right" x={width - 2} y={pad + plotHeight * t + 4} textAnchor="end">{`${Math.round(capRight * (1 - t))}${secondaryUnit}`}</text>}
            </g>
          ))}
          {visibleSeries.map(({ line, index }) => {
            const values = line.values || [];
            const strokeColor = metrics[index].color;
            const pointAt = (point, valueIndex) => ({
              x: xAt(point, valueIndex, values.length),
              y: plotBottom - plotHeight * Math.max(0, Math.min(1, Number(point.value) / capOf(metrics[index].axis))),
              point,
              valueIndex,
            });
            type Point = { x: number; y: number; point: any; valueIndex: number };
            const segments: Point[][] = [];
            let segment: Point[] = [];
            const intervals = values.slice(1).map((point, i) => timestamp(point) - timestamp(values[i])).filter((interval) => Number.isFinite(interval) && interval > 0).sort((a, b) => a - b);
            const gapLimit = intervals.length ? Math.max(90_000, intervals[Math.floor(intervals.length / 2)] * 3) : Infinity;
            values.forEach((point, valueIndex) => {
              if (segment.length && timestamp(point) - timestamp(values[valueIndex - 1]) > gapLimit) { segments.push(segment); segment = []; }
              if (validPoint(point)) segment.push(pointAt(point, valueIndex));
              else if (segment.length) { segments.push(segment); segment = []; }
            });
            if (segment.length) segments.push(segment);
            return (
              <g key={line.name}>
                {segments.map((items, segmentIndex) => {
                  const coords = items.map(({ x, y }) => `${x},${y}`).join(' ');
                  const area = `${items[0].x},${plotBottom} ${coords} ${items[items.length - 1].x},${plotBottom}`;
                  return (
                    <g key={segmentIndex}>
                      <polygon points={area} fill={`url(#chart-fill-${index})`} />
                      <polyline points={coords} fill="none" stroke={strokeColor} strokeWidth="3" strokeLinejoin="round" strokeLinecap="round" strokeDasharray={metrics[index].dash || undefined} />
                    </g>
                  );
                })}
                {values.length <= 48 && segments.flat().map(({ x, y, point, valueIndex }) => {
                  const label = `${humanTime(point.time)} · ${point.value}${metrics[index].lineUnit}`;
                  const shape = index % 3;
                  return (
                    <g key={`${point.time}-${valueIndex}`}>
                      {shape === 0 && <circle cx={x} cy={y} r="3.5" fill={strokeColor}><title>{label}</title></circle>}
                      {shape === 1 && <rect x={x - 3.2} y={y - 3.2} width="6.4" height="6.4" fill={strokeColor}><title>{label}</title></rect>}
                      {shape === 2 && <polygon points={`${x},${y - 4} ${x + 4},${y} ${x},${y + 4} ${x - 4},${y}`} fill={strokeColor}><title>{label}</title></polygon>}
                    </g>
                  );
                })}
              </g>
            );
          })}
          {!visibleSeries.length && (
            <text x={width / 2} y={plotBottom / 2} textAnchor="middle" className="axis-time">所有序列已隐藏，点击上方图例重新显示</text>
          )}
          {hoverX != null && hoverRows.length > 0 && (
            <g className="chart-hover">
              <line x1={hoverX} x2={hoverX} y1={pad} y2={plotBottom} />
              {visibleSeries.map(({ line, index }) => {
                const point = timed ? (line.values || []).reduce((best, candidate) => Number.isFinite(timestamp(candidate)) && (!best || Math.abs(timestamp(candidate) - (timeMin + hover.ratio * (timeMax - timeMin))) < Math.abs(timestamp(best) - (timeMin + hover.ratio * (timeMax - timeMin)))) ? candidate : best, null) : line.values?.[hover.index];
                if (!point || !validPoint(point)) return null;
                const y = plotBottom - plotHeight * Math.max(0, Math.min(1, Number(point.value) / capOf(metrics[index].axis)));
                return <circle key={`hover-${index}`} cx={xAt(point, hover.index, line.values.length)} cy={y} r="5" fill={metrics[index].color} stroke="var(--ant-color-bg-container)" strokeWidth="2" />;
              })}
            </g>
          )}
          {chartTimes.map((time, index) => (
            <text className="axis-time" key={`${time}-${index}`} x={[pad, width / 2, width - pad][index]} y={height - 2} textAnchor={index === 0 ? 'start' : index === 2 ? 'end' : 'middle'}>
              {chartTime(time)}
            </text>
          ))}
        </svg>
        {hover && hoverRows.length > 0 && (
          <div className="chart-tooltip" role="status" style={{ left: `${Math.max(12, Math.min(88, hover.percent))}%` }}>
            {hoverTime && <div className="chart-tooltip-time">{humanTime(hoverTime)}</div>}
            {hoverRows.map((row) => (
              <div className="chart-tooltip-row" key={row.name}>
                <i style={{ background: row.color }} />
                <span>{row.name}</span>
                <b>{(row.value ?? 0).toFixed(1)}{row.unit}</b>
              </div>
            ))}
          </div>
        )}
      </div>
      <Text type="secondary">采样 {sampleCount} 次 · 缺失数据保留为空档 · 悬停查看具体数值</Text>
      <p className="sr-only">
        图表摘要：{title}，共 {sampleCount} 次采样。
        {metrics.map((line) => line.latest == null ? `${line.name}暂无数据` : `${line.name}最新 ${line.latest.toFixed(1)}${line.lineUnit}，最低 ${line.min.toFixed(1)}${line.lineUnit}，最高 ${line.max.toFixed(1)}${line.lineUnit}`).join('；')}。
      </p>
      <details className="chart-data">
        <summary>查看数据表（{dataRows.length} 行）</summary>
        <div className="chart-data-scroll">
          <table>
            <caption className="sr-only">{title} 采样数据表</caption>
            <thead>
              <tr>
                <th scope="col">时间</th>
                {metrics.map((line) => <th scope="col" key={line.name}>{line.name}{line.lineUnit ? `（${line.lineUnit}）` : ''}</th>)}
              </tr>
            </thead>
            <tbody>
              {dataRows.map((row) => (
                <tr key={row.time || row.index}>
                  <th scope="row">{row.time ? humanTime(row.time) : `第 ${row.index + 1} 次`}</th>
                  {row.values.map((value, index) => <td key={index}>{value == null || !Number.isFinite(value) ? '—' : value.toFixed(1)}</td>)}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </details>
    </Card>
  );
}

export const LineChart = React.memo(LineChartBase);
export default LineChart;
