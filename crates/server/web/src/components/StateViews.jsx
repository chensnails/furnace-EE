import React from 'react';
import { Alert, Button, Card, Skeleton, Space, Typography } from 'antd';
import Empty from './Empty';

const { Text } = Typography;

export function PageSkeleton({ rows = 4 }) {
  return (
    <div className="page-skeleton" aria-busy="true" aria-label="页面加载中">
      <Skeleton active paragraph={{ rows: 1 }} title={{ width: '28%' }} />
      <div className="stat-grid">
        {Array.from({ length: 4 }).map((_, index) => (
          <Card key={index}><Skeleton active paragraph={{ rows: 1 }} title={{ width: '50%' }} /></Card>
        ))}
      </div>
      <Card><Skeleton active paragraph={{ rows }} /></Card>
    </div>
  );
}

export function ErrorState({ title = '加载失败', message, onRetry }) {
  return (
    <Card className="state-card">
      <Alert
        type="error"
        showIcon
        message={title}
        description={message || '请求没有成功，请检查服务端状态后重试。'}
        action={onRetry ? <Button size="small" onClick={onRetry}>重试</Button> : undefined}
      />
    </Card>
  );
}

export function EmptyState({ title, description, action }) {
  return (
    <div className="empty-state">
      <Empty title={title} description={description} />
      {action && <Space>{action}</Space>}
    </div>
  );
}

export function InlineHint({ children }) {
  return <Text type="secondary" className="card-description">{children}</Text>;
}
