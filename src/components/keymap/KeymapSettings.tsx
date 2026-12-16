import { Icon } from "../Icon";
import { useState } from "react";
import { applyKeymap, type KeymapBinding, type KeymapDevice } from "../../api/client";
import { changedDevices, configurationError, keymapChanges } from "../../lib/keymap";
import { DetailsDialog } from "../DetailsDialog";
import { ConfigurationAction } from "../ConfigurationAction";
import { FactList } from "../FactList";
import { Tabs } from "../Tabs";
import { GroupHeading } from "../GroupCard";
import { Surface } from "../Surface";
import { KeyboardSettingsArtwork } from "../control/KeyboardSettingsArtwork";
import { KeymapPreview } from "./KeymapPreview";
import { KeymapActionEditor } from "./KeymapActionEditor";
import { KeymapBindingList } from "./KeymapBindingList";
import { KeymapFiles } from "./KeymapFiles";
import type { useKeymap } from "./useKeymap";

const devices = [{ value: "keyboard", label: "键盘" }, { value: "mouse", label: "鼠标" }] as const;

export function KeymapSettings({ active, model }: { active: boolean; model: ReturnType<typeof useKeymap> }) {
  const { profile, draft, busy, error } = model;
  const [recording, setRecording] = useState(false);
  const hasDraft = !!profile && !!draft;
  const locked = busy || recording || !active;
  const invalid = draft ? configurationError(draft) : null, changes = profile && draft ? keymapChanges(profile, draft) : [];
  const changed = profile && draft ? changedDevices(profile, draft).devices.length > 0 : false;
  const count = profile?.configuration.devices.reduce((total, item) => total + item.bindings.length, 0);
  const issues = [profile?.runtime.error, error].filter(Boolean);
  const title = "按键映射与宏";
  return <Surface as="section" variant="inset" className="ccc-keyboard-entry" aria-label={title}>
    <GroupHeading title={title} level="h3" description={<div className="ccc-keyboard-settings-status" role="status">
      <strong>{issues.length ? "操作失败 · 查看详情" : !profile ? "正在读取映射" : recording ? "录制中 · 映射暂停" : profile.runtime.running ? `映射运行中 · ${count} 项` : `${count} 项映射`}</strong>
    </div>} actions={<>
      <KeymapEditor model={model} active={active} locked={locked} recording={recording} onRecordingChange={setRecording} />
      <DetailsDialog title="映射详情" label="详情" className="ccc-keyboard-entry-info">
        <p>映射仅在控制台运行时生效。退出后停止，锁屏、高权限程序或独占输入游戏中可能不可用。</p>
        {profile && <FactList compact facts={[
          { label: "键盘映射", value: profile.configuration.devices.find(device => device.device === "keyboard")?.enabled ? "开启" : "关闭" },
          { label: "鼠标映射", value: profile.configuration.devices.find(device => device.device === "mouse")?.enabled ? "开启" : "关闭" },
          { label: "运行状态", value: profile.runtime.running ? "执行中" : "未启用" },
        ]} />}
        {profile?.runtime.error && <p className="ccc-control-caption is-warn"><Icon name="warning" size={16} />{profile.runtime.error}</p>}
        {error && <p className="ccc-control-error"><Icon name="error" size={16} />{error}</p>}
      </DetailsDialog>
    </>} />
    {hasDraft && <>
      {invalid && <p className="ccc-control-error" role="status">{invalid}</p>}
      <ConfigurationAction revision={JSON.stringify([profile.revision, draft])} label="按键映射与宏" applyLabel="应用按键映射"
        disabled={!active || locked || !!invalid || !changed}
        onConfirm={() => draft ? model.run(() => applyKeymap(profile.revision, draft), "映射已更新") : undefined}>
        <KeymapPreview items={changes} />
      </ConfigurationAction>
    </>}
    <KeyboardSettingsArtwork kind="mapping" />
  </Surface>;
}

function KeymapEditor({ model, active, locked, recording, onRecordingChange }: {
  model: ReturnType<typeof useKeymap>;
  active: boolean; locked: boolean; recording: boolean; onRecordingChange: (recording: boolean) => void;
}) {
  const [device, setDevice] = useState<KeymapDevice>("keyboard");
  const [selected, setSelected] = useState<number | null>(null);
  const { profile, draft } = model;
  if (!profile || !draft) return null;
  const group = draft.devices.find(group => group.device === device);
  const binding = group?.bindings.find(binding => binding.trigger === selected);
  const changeBinding = (next: KeymapBinding) => {
    if (!group) return;
    model.changeGroup({ ...group, bindings: group.bindings.map(binding => binding.trigger === selected ? next : binding) });
    setSelected(next.trigger);
  };
  const content = group && <div className="ccc-keymap-columns">
    <Surface as="div" variant="inset" className="ccc-keymap-section">
      <KeymapBindingList group={group} selected={selected} enabled={group.enabled}
        disabled={locked} onSelect={setSelected} onChange={model.changeGroup}
        onToggle={enabled => { if (!locked) void model.toggle(device, enabled); }} />
    </Surface>
    {binding && <Surface as="div" variant="inset" className="ccc-keymap-section">
      <KeymapActionEditor active={active} binding={binding} device={device} configuration={draft}
        disabled={locked && !recording} recording={recording} onRecordingChange={onRecordingChange} onChange={changeBinding}
        onRemove={() => {
          model.changeGroup({ ...group, bindings: group.bindings.filter(binding => binding.trigger !== selected) });
          setSelected(null);
        }} />
    </Surface>}
  </div>;
  return <DetailsDialog title="编辑按键映射与宏" label="编辑映射" icon="edit" editor wide busy={recording}>
    <div className="ccc-keymap-workspace">
      <Tabs label="映射设备" value={device} disabled={model.busy || recording}
        tabs={devices.map(option => ({ ...option, content }))}
        onChange={value => { setDevice(value); setSelected(null); }} />
      <Surface as="div" variant="inset" className="ccc-keymap-section">
        <KeymapFiles draft={draft} disabled={locked || !active} onImport={next => { model.setDraft(next); setSelected(null); }} />
      </Surface>
    </div>
  </DetailsDialog>;
}
