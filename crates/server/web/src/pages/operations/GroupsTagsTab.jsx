import React, { useState } from 'react';
import { Button, Card, Input, Modal, Select, Typography } from 'antd';
import SectionTitle from '../../components/SectionTitle';
import { Toast } from '../../lib/toast';
import { ErrorState } from '../../components/StateViews';
import { errorText } from '../../lib/api';
import { useResource } from '../../hooks/useResource';

const { Text } = Typography;

export default function GroupsTagsTab({ api, devices }) {
  const resource = useResource(async (signal) => {
    const [groupData, tagData] = await Promise.all([api('/api/admin/groups', { signal }), api('/api/admin/tags', { signal })]);
    return { groups: groupData.groups || [], tags: tagData.tags || [] };
  }, [api]);
  const groups = resource.data?.groups || [];
  const tags = resource.data?.tags || [];
  const [values, setValues] = useState({ group: '', tag: '', device: '', tagDevice: '' });
  const [saving, setSaving] = useState(false);
  const [pendingDelete, setPendingDelete] = useState(null);
  const setValue = (key, value) => setValues((previous) => ({ ...previous, [key]: value }));
  const deviceOptions = devices.map((device) => ({ value: device.client_id, label: device.note || device.hostname || device.client_id }));

  async function mutate(run, successMessage = '已保存') {
    setSaving(true);
    try {
      await run();
      Toast.success({ content: successMessage });
      resource.reload();
    } catch (error) {
      Toast.error({ content: errorText(error) });
    } finally {
      setSaving(false);
    }
  }

  async function confirmDelete() {
    if (!pendingDelete) return;
    const { kind, item } = pendingDelete;
    await mutate(async () => {
      await api(`/api/admin/${kind === 'group' ? 'groups' : 'tags'}/${item.id}`, { method: 'DELETE' });
      setPendingDelete(null);
    }, `${kind === 'group' ? '分组' : '标签'}已删除`);
  }

  return (
    <>
      {resource.error && <ErrorState message={resource.error} onRetry={resource.reload} />}
      <Modal
        title={`删除${pendingDelete?.kind === 'group' ? '分组' : '标签'}`}
        open={Boolean(pendingDelete)}
        onOk={() => void confirmDelete()}
        onCancel={() => !saving && setPendingDelete(null)}
        okText="删除"
        cancelText="取消"
        confirmLoading={saving}
        okButtonProps={{ danger: true }}
      >
        确定删除“{pendingDelete?.item.name}”吗？设备本身不会被删除。
      </Modal>
      <div className="ops-two-col">
        <Card className="inner-card">
          <SectionTitle>设备分组</SectionTitle>
          <Text type="secondary">按部门、地点或用途归类；设备中心可按分组筛选，便于批次巡检。</Text>
          <div className="inline-create">
            <Input value={values.group} onChange={(event) => setValue('group', event.target.value)} placeholder="输入分组名称" aria-label="分组名称" />
            <Button type="primary" loading={saving} onClick={() => values.group.trim() && mutate(() => api('/api/admin/groups', { method: 'POST', json: { name: values.group } }), '分组已创建')}>新建分组</Button>
          </div>
          <Select className="full-select" value={values.device} onChange={(value) => setValue('device', value)} placeholder="选择待分配设备" aria-label="选择待分配设备" options={deviceOptions} showSearch optionFilterProp="label" />
          {groups.map((group) => (
            <div className="entity-row" key={group.id}>
              <i style={{ background: group.color }} />
              <b>{group.name}</b>
              <Text type="secondary">{group.device_count} 台</Text>
              <Button size="small" disabled={!values.device} onClick={() => mutate(() => api(`/api/admin/groups/${group.id}/members`, { method: 'POST', json: { client_id: values.device } }), '已加入分组')}>加入</Button>
              <Button size="small" type="secondary" disabled={!values.device} onClick={() => mutate(() => api(`/api/admin/groups/${group.id}/members`, { method: 'DELETE', json: { client_id: values.device } }), '已移出分组')}>移除</Button>
              <Button size="small" type="danger" onClick={() => setPendingDelete({ kind: 'group', item: group })}>删除</Button>
            </div>
          ))}
        </Card>
        <Card className="inner-card">
          <SectionTitle>设备标签</SectionTitle>
          <Text type="secondary">标记负责人、用途或处理状态；标签可跨分组使用，也可在设备中心筛选。</Text>
          <div className="inline-create">
            <Input value={values.tag} onChange={(event) => setValue('tag', event.target.value)} placeholder="输入标签名称" aria-label="标签名称" />
            <Button type="primary" loading={saving} onClick={() => values.tag.trim() && mutate(() => api('/api/admin/tags', { method: 'POST', json: { name: values.tag } }), '标签已创建')}>新建标签</Button>
          </div>
          <Select className="full-select" value={values.tagDevice} onChange={(value) => setValue('tagDevice', value)} placeholder="选择要添加标签的设备" aria-label="选择目标设备" options={deviceOptions} showSearch optionFilterProp="label" />
          {tags.map((tag) => (
            <div className="entity-row" key={tag.id}>
              <i style={{ background: tag.color }} />
              <b>{tag.name}</b>
              <Text type="secondary">{tag.device_count} 台</Text>
              <Button size="small" disabled={!values.tagDevice} onClick={() => mutate(() => api(`/api/admin/tags/${tag.id}/members`, { method: 'POST', json: { client_id: values.tagDevice } }), '已添加标签')}>添加到所选设备</Button>
              <Button size="small" type="secondary" disabled={!values.tagDevice} onClick={() => mutate(() => api(`/api/admin/tags/${tag.id}/members`, { method: 'DELETE', json: { client_id: values.tagDevice } }), '已移除标签')}>从所选设备移除</Button>
              <Button size="small" type="danger" onClick={() => setPendingDelete({ kind: 'tag', item: tag })}>删除</Button>
            </div>
          ))}
        </Card>
      </div>
    </>
  );
}
