import { useEffect, useState } from 'react';
import { Alert, Button, Card, Form, InputNumber, Space, Typography } from 'antd';
import { errorText } from '../../lib/api';
import { Toast } from '../../lib/toast';
import { DEFAULT_SETTINGS, type NmsSettings } from '../../lib/nms';

const { Text } = Typography;

interface SettingsTabProps {
  api: any;
  settings: NmsSettings;
  onSaved: () => void;
}

/** 轮询与告警阈值设置：全局默认轮询间隔、离线判定次数、利用率与错包率阈值。 */
export default function SettingsTab({ api, settings, onSaved }: SettingsTabProps) {
  const [form] = Form.useForm();
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    form.setFieldsValue(settings);
  }, [form, settings]);

  async function submit() {
    let values: any;
    try {
      values = await form.validateFields();
    } catch {
      return;
    }
    const payload: NmsSettings = {
      poll_interval_sec: Math.round(Number(values.poll_interval_sec)),
      offline_failures: Math.round(Number(values.offline_failures)),
      utilization_threshold: Number(values.utilization_threshold),
      utilization_sustain_sec: Math.round(Number(values.utilization_sustain_sec)),
      error_rate_threshold: Number(values.error_rate_threshold),
    };
    setSaving(true);
    try {
      await api('/api/admin/nms/settings', { method: 'PUT', json: payload });
      Toast.success({ content: '网络管理设置已保存，后续轮询按新参数生效' });
      onSaved();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSaving(false);
    }
  }

  return (
    <Card className="inner-card">
      <Alert
        style={{ marginBottom: 10 }}
        type="info"
        showIcon
        title="参数保存后立即用于后续轮询与告警判定"
        description="已有活动告警不会因阈值调整被追溯修改，需等待下一次轮询按新阈值判定是否恢复；设备可单独设置轮询间隔，0 表示继承这里的全局默认值。指标采样默认保留 30 天，可通过环境变量 FURNACE_NMS_METRICS_RETENTION_DAYS 调整。"
      />
      <Form form={form} layout="vertical" requiredMark="optional" className="nms-settings-form">
        <div className="nms-form-grid">
          <Form.Item
            name="poll_interval_sec"
            label="全局默认轮询间隔"
            rules={[{ required: true, message: '请填写轮询间隔' }]}
            extra="范围 30–86400 秒；设备未单独设置时使用该间隔。"
          >
            <InputNumber min={30} max={86400} precision={0} addonAfter="秒" style={{ width: '100%' }} />
          </Form.Item>
          <Form.Item
            name="offline_failures"
            label="离线判定连续失败次数"
            rules={[{ required: true, message: '请填写离线判定次数' }]}
            extra="连续轮询失败达到该次数后标记设备离线并产生“设备失联”严重告警；成功一次即恢复。"
          >
            <InputNumber min={1} max={20} precision={0} addonAfter="次" style={{ width: '100%' }} />
          </Form.Item>
          <Form.Item
            name="utilization_threshold"
            label="端口利用率告警阈值"
            rules={[{ required: true, message: '请填写利用率阈值' }]}
            extra="物理端口利用率（入向/出向较大值 ÷ 链路速率）达到该百分比时进入持续计时。"
          >
            <InputNumber min={1} max={100} precision={1} step={5} addonAfter="%" style={{ width: '100%' }} />
          </Form.Item>
          <Form.Item
            name="utilization_sustain_sec"
            label="利用率持续时长"
            rules={[{ required: true, message: '请填写持续时长' }]}
            extra="利用率连续达到阈值超过该时长后才产生“利用率过高”告警；0 表示立即告警。"
          >
            <InputNumber min={0} max={86400} precision={0} step={60} addonAfter="秒" style={{ width: '100%' }} />
          </Form.Item>
          <Form.Item
            name="error_rate_threshold"
            label="错包率告警阈值"
            rules={[{ required: true, message: '请填写错包率阈值' }]}
            extra="单个端口本次采样间隔的错包占比达到该百分比（且错包 ≥ 10 个或报文 ≥ 100 个）时产生“错包率过高”告警。"
          >
            <InputNumber min={0.01} max={100} precision={2} step={0.1} addonAfter="%" style={{ width: '100%' }} />
          </Form.Item>
        </div>
        <Space wrap size={8}>
          <Button type="primary" loading={saving} onClick={() => void submit()}>保存设置</Button>
          <Button disabled={saving} onClick={() => form.setFieldsValue(settings)}>恢复当前已保存值</Button>
          <Button disabled={saving} onClick={() => form.setFieldsValue(DEFAULT_SETTINGS)}>填入默认值</Button>
        </Space>
      </Form>
      <Text type="secondary" className="nms-form-hint">
        默认值：每 {DEFAULT_SETTINGS.poll_interval_sec} 秒轮询一次；连续失败 {DEFAULT_SETTINGS.offline_failures} 次判定离线；利用率 ≥ {DEFAULT_SETTINGS.utilization_threshold}% 持续 {DEFAULT_SETTINGS.utilization_sustain_sec} 秒告警；错包率 ≥ {DEFAULT_SETTINGS.error_rate_threshold}% 告警。
      </Text>
    </Card>
  );
}
