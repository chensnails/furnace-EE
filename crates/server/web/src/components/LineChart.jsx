import React, { useMemo, useRef, useState } from 'react';
import { Card, Typography } from 'antd';
import Empty from './Empty';
import SectionTitle from './SectionTitle';
import { chartTime, humanTime } from '../lib/format';

const { Text } = Typography;

const SERIES_COLORS = ['#6bbcff', '#a78bfa', '#51d0a3', '#ffb86b'];

function LineChartBase({ title, points = [], series, unit = '', color = '#6bbcff', max, empty }) {
  const [hover, setHover] = useState(null);
  const containerRef = useRef(null);
  const list = series?.length ? series : [{ name: title, values: points, color }];
  const metrics = useMemo(() => list.map((line, index) => {
    const values = (line.values || []).map((point) => Number(point.value)).filter(Number.isFinite);
    return {
      ...line,
      color: line.color || SERIES_COLORS[index % SERIES_COLORS.length],
      latest: values.at(-1),
      min: values.length ? Math.min(...values) : 0,
      max: values.length ? Math.max(...values) : 0,
    };
  }), [list]);
  const merged = list.flatMap((item) => item.values || []).filter((v) => Number.isFinite(Number(v.value)));
  if (!merged.length) {
    return (
      <Card className="inner-card chart-card">
        <SectionTitle>{title}</SectionTitle>
        <Empty title={empty || '暂无数据'} />
      </Card>
    );
  }
  const cap = max || Math.max(1, ...merged.map((v) => Number(v.value)));
  const width = 800;
  const height = 212;
  const pad = 28;
  const plotBottom = height - pad - 20;
  const plotHeight = plotBottom - pad;
  // 时间轴取第一条序列的首/中/末采样；用合并后的数组会让标签重复或错序。
  const axisValues = (list[0]?.values || []).filter((point) => point?.time);
  const chartTimes = axisValues.length ? [axisValues[0].time, axisValues[Math.floor((axisValues.length - 1) / 2)].time, axisValues.at(-1).time] : [];
  const sampleCount = Math.max(...list.map((line) => (line.values || []).length));
  const hoverX = hover == null ? null : pad + (width - pad * 2) * (sampleCount < 2 ? 0.5 : hover.index / (sampleCount - 1));

  function updateHover(clientX) {
    const rect = containerRef.current?.getBoundingClientRect();
    if (!rect || !rect.width) return;
    const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    const index = Math.round(ratio * (sampleCount - 1));
    setHover({ index, percent: ratio * 100 });
  }
  function onPointerMove(event) {
    if (event.touches?.[0]) updateHover(event.touches[0].clientX);
    else updateHover(event.clientX);
  }
  const hoverRows = hover ? list.map((line, index) => {
    const point = line.values?.[hover.index];
    return { name: metrics[index].name, color: metrics[index].color, value: point ? Number(point.value) : null, time: point?.time };
  }).filter((row) => row.value != null) : [];
  const hoverTime = hoverRows.find((row) => row.time)?.time || axisValues[hover?.index]?.time;

  return (
    <Card className="inner-card chart-card">
      <div className="chart-heading">
        <div>
          <SectionTitle>{title}</SectionTitle>
          <Text type="secondary">最新 {metrics.map((line) => `${line.name} ${line.latest.toFixed(1)}${unit}`).join(' · ')}</Text>
        </div>
        <span className="chart-legends">
          {metrics.map((line) => (
            <span className="chart-legend" key={line.name}>
              <i style={{ background: line.color }} />
              {line.name} {line.min.toFixed(1)}–{line.max.toFixed(1)}{unit}
            </span>
          ))}
        </span>
      </div>
      <div className="chart-canvas" ref={containerRef}>
        <svg
          className="line-chart"
          viewBox={`0 0 ${width} ${height}`}
          role="img"
          aria-label={`${title}，最新 ${metrics.map((line) => `${line.name} ${line.latest.toFixed(1)}${unit}`).join('，')}`}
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
              <text x="0" y={pad + plotHeight * t + 4}>{`${Math.round(cap * (1 - t))}${unit}`}</text>
            </g>
          ))}
          {list.map((line, index) => {
            const values = line.values || [];
            const strokeColor = metrics[index].color;
            const pointAt = (point, valueIndex) => ({
              x: pad + (width - pad * 2) * (values.length < 2 ? 0.5 : valueIndex / (values.length - 1)),
              y: plotBottom - plotHeight * Math.max(0, Math.min(1, Number(point.value) / cap)),
              point,
              valueIndex,
            });
            const segments = [];
            let segment = [];
            values.forEach((point, valueIndex) => {
              if (Number.isFinite(Number(point.value))) segment.push(pointAt(point, valueIndex));
              else if (segment.length) { segments.push(segment); segment = []; }
            });
            if (segment.length) segments.push(segment);
            return (
              <g key={line.name}>
                {segments.map((items, segmentIndex) => {
                  const coords = items.map(({ x, y }) => `${x},${y}`).join(' ');
                  const area = `${items[0].x},${plotBottom} ${coords} ${items.at(-1).x},${plotBottom}`;
                  return (
                    <g key={segmentIndex}>
                      <polygon points={area} fill={`url(#chart-fill-${index})`} />
                      <polyline points={coords} fill="none" stroke={strokeColor} strokeWidth="3" strokeLinejoin="round" strokeLinecap="round" strokeDasharray={line.dash || undefined} />
                    </g>
                  );
                })}
                {values.length <= 48 && segments.flat().map(({ x, y, point, valueIndex }) => (
                  <circle key={`${point.time}-${valueIndex}`} cx={x} cy={y} r="3.5" fill={strokeColor}>
                    <title>{`${humanTime(point.time)} · ${point.value}${unit}`}</title>
                  </circle>
                ))}
              </g>
            );
          })}
          {hoverX != null && hoverRows.length > 0 && (
            <g className="chart-hover">
              <line x1={hoverX} x2={hoverX} y1={pad} y2={plotBottom} />
              {list.map((line, index) => {
                const point = line.values?.[hover.index];
                if (!point || !Number.isFinite(Number(point.value))) return null;
                const y = plotBottom - plotHeight * Math.max(0, Math.min(1, Number(point.value) / cap));
                return <circle key={`hover-${index}`} cx={hoverX} cy={y} r="5" fill={metrics[index].color} stroke="var(--ant-color-bg-container)" strokeWidth="2" />;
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
                <b>{row.value.toFixed(1)}{unit}</b>
              </div>
            ))}
          </div>
        )}
      </div>
      <Text type="secondary">采样 {sampleCount} 次 · 缺失数据保留为空档 · 悬停查看具体数值</Text>
    </Card>
  );
}

export const LineChart = React.memo(LineChartBase);
export default LineChart;
