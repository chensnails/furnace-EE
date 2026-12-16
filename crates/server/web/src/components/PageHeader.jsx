import React from 'react';
import { Typography } from 'antd';

const { Title, Text } = Typography;

export function PageHeader({ overline, title, description, extra }) {
  return (
    <div className="page-heading">
      <div>
        {overline && <Text className="overline">{overline}</Text>}
        <Title level={1} className="page-title">{title}</Title>
        {description && <Text type="secondary">{description}</Text>}
      </div>
      {extra}
    </div>
  );
}

export default PageHeader;
