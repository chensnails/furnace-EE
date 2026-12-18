import React from 'react';
import { Button, Card, Space, Typography } from 'antd';
import { SESSION_KEY } from '../lib/constants';
import { errorText } from '../lib/api';

const { Title, Text } = Typography;

export default class AppErrorBoundary extends React.Component<{ children: React.ReactNode }, { error: Error | null }> {
  constructor(props) {
    super(props);
    this.state = { error: null };
  }
  static getDerivedStateFromError(error) {
    return { error };
  }
  componentDidCatch(error) {
    console.error('Furnace UI render error', error);
  }
  render() {
    if (!this.state.error) return this.props.children;
    return (
      <main className="fatal-error">
        <Card>
          <Title level={1} className="page-title">页面加载失败</Title>
          <Text type="secondary">{errorText(this.state.error)}</Text>
          <Space>
            <Button type="primary" onClick={() => location.reload()}>重新加载</Button>
            <Button onClick={() => { sessionStorage.removeItem(SESSION_KEY); location.reload(); }}>重新登录</Button>
          </Space>
        </Card>
      </main>
    );
  }
}
