import React from 'react';
import { Empty as AntEmpty } from 'antd';

// 统一空态：主标题 + 可选说明，替代各页面重复拼装的 Empty。
export default function Empty({ title, description, ...props }) {
  return (
    <AntEmpty
      image={AntEmpty.PRESENTED_IMAGE_SIMPLE}
      description={(
        <span className="empty-copy">
          <b>{title}</b>
          {description && <small>{description}</small>}
        </span>
      )}
      {...props}
    />
  );
}
