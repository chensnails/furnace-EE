import React from 'react';
import { Button, Card, Input, Typography } from 'antd';
import { RadarChartOutlined as IconActivity } from '@ant-design/icons';

const { Title, Text } = Typography;

export default function LoginPage({ onSubmit, error, busy }) {
  return (
    <main className="login-page" id="main-content">
      <Card className="login-card">
        <div className="login-brand">
          <div className="brand-icon" aria-hidden="true"><IconActivity size="large" /></div>
          <div><b>Furnace</b><span>桌面运维中心</span></div>
        </div>
        <Text type="secondary" className="overline">FURNACE OPERATIONS</Text>
        <Title level={1} className="page-title login-title">登录控制台</Title>
        <Text type="secondary">统一管理终端状态、告警和运维任务。</Text>
        <form className="login-form" onSubmit={onSubmit} noValidate>
          <label htmlFor="login-username">用户名
            <Input id="login-username" name="username" autoComplete="username" autoFocus placeholder="请输入管理用户名" aria-invalid={Boolean(error) || undefined} aria-describedby={error ? 'login-error' : undefined} />
          </label>
          <label htmlFor="login-password">密码
            <Input id="login-password" name="password" type="password" autoComplete="current-password" placeholder="请输入管理密码" aria-invalid={Boolean(error) || undefined} aria-describedby={error ? 'login-error' : undefined} />
          </label>
          {error && <Text id="login-error" role="alert" type="danger">{error}</Text>}
          <Button htmlType="submit" type="primary" loading={busy} block>进入控制台</Button>
        </form>
        <Text type="secondary" className="login-tip">登录信息仅保存在当前标签页，关闭页面后失效。</Text>
      </Card>
    </main>
  );
}
