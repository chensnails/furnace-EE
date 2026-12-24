import { useEffect, useState } from 'react';
import { Alert, Button, Card, Form, Input, InputNumber, Space, Tag, Typography } from 'antd';
import { ExportOutlined, SyncOutlined } from '@ant-design/icons';
import { errorText } from '../../lib/api';
import { humanTime, relativeTime } from '../../lib/format';
import { Toast } from '../../lib/toast';
import { DEFAULT_SETTINGS, syncStatusMeta, type NmsSettings, type NmsTestResult } from '../../lib/nms';

const { Text } = Typography;

interface SettingsTabProps {
  api: any;
  settings: NmsSettings;
  onSaved: () => void;
  onSync?: () => Promise<unknown>;
  syncing?: boolean;
}

/** LibreNMS 接入设置：地址、同步周期、只读令牌加密保存、连接测试与立即同步。 */
export default function SettingsTab({ api, settings, onSaved, onSync, syncing }: SettingsTabProps) {
  const [form] = Form.useForm();
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<NmsTestResult | null>(null);
  const [testError, setTestError] = useState('');

  useEffect(() => {
    form.setFieldsValue({ base_url: settings.base_url, sync_interval_sec: settings.sync_interval_sec, token: '' });
  }, [form, settings]);

  async function submit() {
    let values: any;
    try {
      values = await form.validateFields();
    } catch {
      return;
    }
    setSaving(true);
    try {
      await api('/api/admin/nms/settings', {
        method: 'PUT',
        json: {
          base_url: String(values.base_url || '').trim(),
          sync_interval_sec: Math.round(Number(values.sync_interval_sec)),
          token: String(values.token || '').trim(),
        },
      });
      form.setFieldValue('token', '');
      Toast.success({ content: 'LibreNMS 接入设置已保存；令牌已加密存储，不会在页面回显' });
      setTestResult(null);
      setTestError('');
      onSaved();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSaving(false);
    }
  }

  async function testConnection() {
    let values: any = {};
    try {
      values = await form.validateFields(['base_url', 'sync_interval_sec']);
    } catch {
      return;
    }
    setTesting(true);
    setTestResult(null);
    setTestError('');
    try {
      const result = await api('/api/admin/nms/settings/test', {
        method: 'POST',
        json: {
          base_url: String(values.base_url || '').trim(),
          token: String(form.getFieldValue('token') || '').trim(),
        },
      });
      setTestResult(result);
      Toast.success({ content: `LibreNMS ${result?.version || ''} 连接正常` });
    } catch (reason) {
      setTestError(errorText(reason));
    } finally {
      setTesting(false);
    }
  }

  const syncMeta = syncStatusMeta(settings.last_sync_status);
  return (
    <Card className="inner-card">
      <Alert
        style={{ marginBottom: 10 }}
        type="info"
        showIcon
        title="复用现有 LibreNMS 采集与告警引擎"
        description="Furnace 仅通过只读 API 同步设备、端口、LLDP 链路与告警快照，负责资产/IPAM 关联与统一门户，不执行 SNMP 轮询，也不会修改 LibreNMS 配置。API 令牌使用 ring AES-256-GCM 加密保存于数据库，并依赖 nms.key 主密钥，备份数据库时请一并备份 nms.key。"
      />
      <div className="nms-toolbar">
        <Space wrap size={8}>
          <Tag color={settings.token_configured ? 'green' : 'red'}>{settings.token_configured ? `令牌已配置 ${settings.token_masked}` : '尚未配置令牌'}</Tag>
          <Tag color={syncMeta.color}>{syncMeta.label}</Tag>
          {settings.server_version && <Tag color="blue">LibreNMS {settings.server_version}</Tag>}
        </Space>
        <Space wrap size={8}>
          {settings.base_url && (
            <Button icon={<ExportOutlined />} href={settings.base_url} target="_blank" rel="noreferrer">打开 LibreNMS</Button>
          )}
          {onSync && <Button icon={<SyncOutlined />} loading={syncing} onClick={() => void onSync()}>立即同步</Button>}
        </Space>
      </div>
      {settings.last_sync_status === 'error' && (
        <Alert
          style={{ marginBottom: 10 }}
          type="error"
          showIcon
          title="最近一次同步失败"
          description={settings.last_sync_error || '请检查 LibreNMS 地址、令牌与网络连通性'}
        />
      )}
      <Form form={form} layout="vertical" requiredMark="optional" className="nms-settings-form" initialValues={DEFAULT_SETTINGS}>
        <div className="nms-form-grid">
          <Form.Item
            name="base_url"
            label="LibreNMS 服务地址"
            rules={[{ required: true, message: '请输入 LibreNMS 根地址' }]}
            extra="填写服务根地址，例如 http://10.100.20.51:8000；接口路径 /api/v1 与 /api/v0 由系统自动拼接。"
          >
            <Input placeholder="http://10.100.20.51:8000" allowClear />
          </Form.Item>
          <Form.Item
            name="sync_interval_sec"
            label="快照同步周期（秒）"
            rules={[{ required: true, message: '请填写同步周期' }]}
            extra="范围 60–3600 秒；同步仅读取 LibreNMS 只读 API，不影响其自身轮询。"
          >
            <InputNumber min={60} max={3600} precision={0} style={{ width: '100%' }} />
          </Form.Item>
          <Form.Item
            name="token"
            label="LibreNMS API 令牌"
            extra={settings.token_configured ? '留空表示保持已保存的令牌；如需更换，请填写新的只读 API 令牌。' : '在 LibreNMS 的 API 设置中创建只读令牌并粘贴到此处。'}
          >
            <Input.Password autoComplete="new-password" placeholder={settings.token_configured ? '留空保持现有令牌' : '粘贴 LibreNMS API 令牌'} />
          </Form.Item>
        </div>
        <Space wrap size={8}>
          <Button type="primary" loading={saving} disabled={testing} onClick={() => void submit()}>保存设置</Button>
          <Button loading={testing} disabled={saving} onClick={() => void testConnection()}>测试连接</Button>
          <Button disabled={saving || testing} onClick={() => form.setFieldsValue({ base_url: settings.base_url, sync_interval_sec: settings.sync_interval_sec, token: '' })}>恢复已保存值</Button>
        </Space>
      </Form>
      {testResult && (
        <Alert
          style={{ marginTop: 10 }}
          type="success"
          showIcon
          title={`连接正常 · LibreNMS ${testResult.version}`}
          description={`服务端统计：${testResult.devices} 台设备、${testResult.ports} 个端口、${testResult.sensors} 个传感器。保存设置后点击“立即同步”即可导入快照。`}
        />
      )}
      {testError && (
        <Alert style={{ marginTop: 10 }} type="error" showIcon title="连接测试失败" description={testError} />
      )}
      <Text type="secondary" className="nms-form-hint">
        最近同步：{settings.last_sync_at ? `${humanTime(settings.last_sync_at)}（${relativeTime(settings.last_sync_at)}）` : '尚未同步'} ·
        服务端设备 {settings.server_devices} 台 / 端口 {settings.server_ports} 个 / 传感器 {settings.server_sensors} 个 ·
        加密方式：{settings.encryption || 'ring AES-256-GCM'} · 模式：{settings.api_mode || 'librenms-readonly'}
      </Text>
    </Card>
  );
}
