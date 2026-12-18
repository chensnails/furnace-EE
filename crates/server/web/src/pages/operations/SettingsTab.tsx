import { useEffect, useState } from 'react';
import { Button, Card, Input } from 'antd';
import SectionTitle from '../../components/SectionTitle';
import { Toast } from '../../lib/toast';
import { ErrorState } from '../../components/StateViews';
import { errorText } from '../../lib/api';
import { useResource } from '../../hooks/useResource';

function NumberField({ id, label, value, min, max, onChange }: any) {
  return (
    <label className="number-field" htmlFor={id}>
      {label}
      <Input id={id} type="number" value={value} min={min} max={max} onChange={(event) => onChange(event.target.value)} />
    </label>
  );
}

const EMPTY_NUMBERS = { offline: '', disk: '', ping: '', telemetry: '', events: '', snapshots: '' };

export default function SettingsTab({ api }: any) {
  const resource = useResource(async (signal) => {
    const [rules, retention] = await Promise.all([api('/api/admin/alert-rules', { signal }), api('/api/admin/retention', { signal })]);
    return { rules, retention };
  }, [api]);
  const [numbers, setNumbers] = useState(EMPTY_NUMBERS);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    const { rules, retention } = resource.data || {};
    if (!rules || !retention) return;
    setNumbers({
      offline: String(rules.offline_minutes ?? 5),
      disk: String(rules.disk_free_percent ?? 10),
      ping: String(rules.ping_failures ?? 3),
      telemetry: String(retention.telemetry_days ?? 90),
      events: String(retention.events_days ?? 365),
      snapshots: String(retention.snapshots_per_device ?? 100),
    });
  }, [resource.data]);

  const setNumber = (key) => (value) => setNumbers((previous) => ({ ...previous, [key]: value }));

  async function save(path, body, message) {
    setSaving(true);
    try {
      await api(path, { method: 'PUT', json: body });
      Toast.success({ content: message });
      resource.reload();
    } catch (error) { Toast.error({ content: errorText(error) }); }
    finally { setSaving(false); }
  }

  function saveRules() {
    void save('/api/admin/alert-rules', {
      offline_minutes: Number(numbers.offline),
      disk_free_percent: Number(numbers.disk),
      ping_failures: Number(numbers.ping),
    }, '告警阈值已保存');
  }

  function saveRetention() {
    void save('/api/admin/retention', {
      telemetry_days: Number(numbers.telemetry),
      events_days: Number(numbers.events),
      snapshots_per_device: Number(numbers.snapshots),
    }, '保留策略已保存');
  }

  return (
    <>
      {resource.error && <ErrorState message={resource.error} onRetry={resource.reload} />}
      <div className="ops-two-col">
        <Card className="inner-card">
          <SectionTitle>告警阈值</SectionTitle>
          <NumberField id="rule-offline" label="离线分钟数" value={numbers.offline} min={2} max={10080} onChange={setNumber('offline')} />
          <NumberField id="rule-disk" label="磁盘剩余百分比" value={numbers.disk} min={1} max={99} onChange={setNumber('disk')} />
          <NumberField id="rule-ping" label="连续 Ping 失败次数" value={numbers.ping} min={1} max={100} onChange={setNumber('ping')} />
          <Button loading={saving} onClick={saveRules}>保存阈值</Button>
        </Card>
        <Card className="inner-card">
          <SectionTitle>数据保留</SectionTitle>
          <NumberField id="retention-telemetry" label="遥测天数" value={numbers.telemetry} min={7} max={3650} onChange={setNumber('telemetry')} />
          <NumberField id="retention-events" label="事件天数" value={numbers.events} min={30} max={3650} onChange={setNumber('events')} />
          <NumberField id="retention-snapshots" label="每设备快照上限" value={numbers.snapshots} min={10} max={1000} onChange={setNumber('snapshots')} />
          <Button loading={saving} onClick={saveRetention}>保存保留策略</Button>
        </Card>
      </div>
    </>
  );
}
