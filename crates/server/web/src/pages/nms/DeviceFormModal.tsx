import { useEffect, useState } from 'react';
import { Alert, Button, Form, Input, InputNumber, Modal, Select, Space, Switch, Typography } from 'antd';
import { errorText } from '../../lib/api';
import { Toast } from '../../lib/toast';
import {
  DEVICE_TYPE_META,
  DEVICE_TYPE_OPTIONS,
  deviceTypeMeta,
  formatUptime,
  probeSummary,
  type NmsCredential,
  type NmsDevice,
  type NmsProbeResult,
} from '../../lib/nms';

const { Text } = Typography;

interface DeviceFormModalProps {
  open: boolean;
  api: any;
  device: NmsDevice | null;
  credentials: NmsCredential[];
  onClose: () => void;
  onSaved: () => void;
}

/** 新增 / 编辑网络设备：支持用当前表单里的地址与凭证探测 SNMP 系统信息并填入厂商型号。 */
export default function DeviceFormModal({ open, api, device, credentials, onClose, onSaved }: DeviceFormModalProps) {
  const [form] = Form.useForm();
  const [saving, setSaving] = useState(false);
  const [probing, setProbing] = useState(false);
  const [probe, setProbe] = useState<NmsProbeResult | null>(null);

  useEffect(() => {
    if (!open) return;
    setProbe(null);
    setSaving(false);
    setProbing(false);
    form.setFieldsValue(device ? {
      name: device.name,
      mgmt_ip: device.mgmt_ip,
      device_type: device.device_type || 'switch',
      vendor: device.vendor || '',
      model: device.model || '',
      location: device.location || '',
      rack: device.rack || '',
      credential_id: device.credential_id ?? undefined,
      poll_interval_sec: device.poll_interval_sec ?? 0,
      enabled: device.enabled !== false,
      notes: device.notes || '',
    } : {
      name: '',
      mgmt_ip: '',
      device_type: 'switch',
      vendor: '',
      model: '',
      location: '',
      rack: '',
      credential_id: undefined,
      poll_interval_sec: 0,
      enabled: true,
      notes: '',
    });
  }, [open, device, form]);

  async function runProbe() {
    let values: any;
    try {
      values = await form.validateFields(['mgmt_ip', 'credential_id']);
    } catch {
      return;
    }
    if (values.credential_id == null || values.credential_id === '') {
      Toast.warning({ content: '请先选择 SNMP 凭证再探测' });
      return;
    }
    setProbing(true);
    setProbe(null);
    try {
      const result = await api('/api/admin/nms/devices/probe', {
        method: 'POST',
        json: { host: String(values.mgmt_ip || '').trim(), credential_id: Number(values.credential_id) },
      });
      setProbe(result);
      if (result?.ok) Toast.info({ content: '探测成功，可点击“填入表单”应用识别结果' });
      else Toast.warning({ content: result?.error || '探测失败' });
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setProbing(false);
    }
  }

  function applyProbe() {
    const identification = probe?.identification;
    if (!probe?.ok || !identification) return;
    const patch: Record<string, any> = {};
    if (identification.vendor) patch.vendor = identification.vendor;
    if (identification.model) patch.model = identification.model;
    const currentType = form.getFieldValue('device_type');
    if (identification.device_type && DEVICE_TYPE_META[identification.device_type] && (identification.device_type !== 'other' || !currentType)) {
      patch.device_type = identification.device_type;
    }
    if (probe.system?.location && !String(form.getFieldValue('location') || '').trim()) patch.location = probe.system.location;
    form.setFieldsValue(patch);
    Toast.success({ content: '已把识别结果填入表单，保存后生效' });
  }

  async function submit() {
    let values: any;
    try {
      values = await form.validateFields();
    } catch {
      return;
    }
    const payload: Record<string, any> = {
      name: String(values.name || '').trim(),
      mgmt_ip: String(values.mgmt_ip || '').trim(),
      device_type: values.device_type,
      vendor: String(values.vendor || '').trim(),
      model: String(values.model || '').trim(),
      location: String(values.location || '').trim(),
      rack: String(values.rack || '').trim(),
      poll_interval_sec: Number(values.poll_interval_sec || 0),
      enabled: Boolean(values.enabled),
      notes: String(values.notes || '').trim(),
    };
    if (device?.id) {
      // 编辑时 0 表示解除凭证绑定；新增时不传表示暂不绑定。
      payload.credential_id = values.credential_id == null || values.credential_id === '' ? 0 : Number(values.credential_id);
    } else if (values.credential_id != null && values.credential_id !== '') {
      payload.credential_id = Number(values.credential_id);
    }
    setSaving(true);
    try {
      if (device?.id) await api(`/api/admin/nms/devices/${device.id}`, { method: 'PUT', json: payload });
      else await api('/api/admin/nms/devices', { method: 'POST', json: payload });
      Toast.success({ content: device?.id ? `设备“${payload.name}”已更新` : `设备“${payload.name || payload.mgmt_ip}”已纳管` });
      onSaved();
      onClose();
    } catch (reason) {
      Toast.error({ content: errorText(reason) });
    } finally {
      setSaving(false);
    }
  }

  const credentialOptions = credentials.map((item) => ({ value: item.id, label: `${item.name}（SNMP v2c）` }));
  const probeOk = Boolean(probe?.ok);

  return (
    <Modal
      open={open}
      title={device?.id ? `编辑设备 · ${device.name}` : '新增网络设备'}
      width={760}
      onCancel={onClose}
      destroyOnHidden
      maskClosable={!saving}
      footer={
        <Space wrap>
          <Button onClick={onClose} disabled={saving}>取消</Button>
          <Button onClick={() => void runProbe()} loading={probing} disabled={saving}>探测设备</Button>
          <Button type="primary" onClick={() => void submit()} loading={saving}>保存</Button>
        </Space>
      }
    >
      <Form form={form} layout="vertical" requiredMark="optional">
        <div className="nms-form-grid">
          <Form.Item name="name" label="设备名称" extra="留空时使用管理地址作为名称">
            <Input maxLength={80} placeholder="如：核心交换机-01" />
          </Form.Item>
          <Form.Item name="mgmt_ip" label="管理地址" rules={[{ required: true, message: '请填写管理 IP 或 IP:端口' }]}>
            <Input maxLength={80} placeholder="如 10.100.20.51 或 10.100.20.51:161" />
          </Form.Item>
          <Form.Item name="device_type" label="设备类型" rules={[{ required: true, message: '请选择设备类型' }]}>
            <Select options={DEVICE_TYPE_OPTIONS} />
          </Form.Item>
          <Form.Item name="credential_id" label="SNMP 凭证" extra="未绑定凭证的设备不会被自动轮询">
            <Select allowClear options={credentialOptions} placeholder="选择 SNMP v2c 凭证" notFoundContent="尚未创建凭证，请先到“凭证”页创建" />
          </Form.Item>
          <Form.Item name="vendor" label="厂商">
            <Input maxLength={80} placeholder="探测后自动识别，可手工修正" />
          </Form.Item>
          <Form.Item name="model" label="型号">
            <Input maxLength={80} placeholder="探测后自动识别，可手工修正" />
          </Form.Item>
          <Form.Item name="location" label="位置">
            <Input maxLength={120} placeholder="如：一号机房 A 排" />
          </Form.Item>
          <Form.Item name="rack" label="机柜">
            <Input maxLength={60} placeholder="如：A-12" />
          </Form.Item>
          <Form.Item name="poll_interval_sec" label="轮询间隔（秒）" extra="0 表示使用“设置”里的全局默认间隔">
            <InputNumber min={0} max={86400} precision={0} style={{ width: '100%' }} />
          </Form.Item>
          <Form.Item name="enabled" label="启用自动轮询" valuePropName="checked">
            <Switch checkedChildren="启用" unCheckedChildren="停用" />
          </Form.Item>
          <Form.Item name="notes" label="备注" className="nms-span-2">
            <Input.TextArea rows={2} maxLength={500} showCount placeholder="用途、责任人等备注信息" />
          </Form.Item>
        </div>
      </Form>
      {probe && (
        probeOk ? (
          <Alert
            type="success"
            showIcon
            className="nms-probe-alert"
            title={`探测成功：${probeSummary(probe)}`}
            description={
              <div className="nms-probe-box">
                <div>识别结果：{deviceTypeMeta(probe.identification?.device_type).label} · {[probe.identification?.vendor, probe.identification?.model].filter(Boolean).join(' ') || '未识别厂商型号'}</div>
                <div>系统名称：{probe.system?.name || '—'} · 位置：{probe.system?.location || '—'} · 联系人：{probe.system?.contact || '—'}</div>
                <div>sysObjectID：{probe.system?.object_id || '—'}</div>
                <div>系统描述：{probe.system?.descr || '—'}</div>
                <div>运行时长：{formatUptime(probe.system?.uptime_seconds)}</div>
              </div>
            }
            action={<Button size="small" type="primary" onClick={applyProbe}>填入表单</Button>}
          />
        ) : (
          <Alert className="nms-probe-alert" type="error" showIcon title="探测失败" description={probe.error || '设备未响应 SNMP 请求'} />
        )
      )}
      <Text type="secondary" className="nms-form-hint">
        探测使用当前表单填写的管理地址与所选凭证；SNMP v2c 团体字在服务端加密保存。
      </Text>
    </Modal>
  );
}
