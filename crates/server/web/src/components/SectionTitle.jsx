import React from 'react';

// 卡片/分区级标题统一为 h2，保持 h1 → h2 的语义层级，视觉尺寸由 CSS 控制。
export default function SectionTitle({ children, className = '' }) {
  return <h2 className={`section-title ${className}`.trim()}>{children}</h2>;
}
