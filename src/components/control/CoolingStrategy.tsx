import { useState, type ReactNode } from "react";
import { CUSTOM_FAN_MODE, FAN_MODES, FAN_MODE_NOISELESS, NOISELESS_FAN_LABEL, PERFORMANCE_OPTION_LABELS,
  fanModeLabel, type FanProfile } from "../../api/client";
import { Button } from "../Button";
import { Dialog } from "../Dialog";
import { SettingRow } from "../GroupCard";
import { SegmentedControl } from "../SegmentedControl";
import { Surface } from "../Surface";
import { CoolingOptions } from "./CoolingOptions";
import { choiceDisabled, optionChoice, type CoolingChoice } from "./cooling-choice";
import { performanceState } from "./format";
import { FanOffsetControl } from "./FanOffsetControl";
import type { CoolingControl } from "./useCoolingControl";

type Pending = { choice: CoolingChoice; revision: string };

export function CoolingStrategy({ model, profile, active, curveAction }: {
  model: CoolingControl; profile: FanProfile | null; active: boolean; curveAction: ReactNode;
}) {
  const [pending, setPending] = useState<Pending | null>(null);
  const options = model.options.value;
  const custom = profile?.currentMode === CUSTOM_FAN_MODE;
  const modes = FAN_MODES.filter(mode => profile?.availableModes.includes(mode.id));
  const control = !profile ? null : !model.readValid ? "状态未读取"
    : profile.selectedMode !== profile.currentMode ? `固件当前报告${fanModeLabel(profile.currentMode)}档`
    : modes.some(mode => mode.id === profile.selectedMode) ? null : fanModeLabel(profile.currentMode);
  const disabled = !model.readValid || !!profile?.blockedReason;
  const customBlock = profile?.customBlockedReason === profile?.curveReadError ? null : profile?.customBlockedReason;
  const optionsDisabled = !!model.options.error;
  const choiceBlocked = (choice: CoolingChoice) => !options || optionsDisabled || choiceDisabled(options, choice, custom, disabled);
  const quietChoice = options && optionChoice(options, "quietMode", true, custom);
  const quietLinked = !!quietChoice && !optionsDisabled && (options?.turboActive || custom && !!options?.quietFan);
  const quietDisabled = quietLinked && quietChoice && choiceBlocked(quietChoice);
  const canConfirm = pending && active && options?.revision === pending.revision && !choiceBlocked(pending.choice);
  if (pending && !canConfirm) setPending(null);
  const choose = (choice: CoolingChoice) => {
    if (!options || model.busy || choiceBlocked(choice)) return;
    if (choice.confirm) setPending({ revision: options.revision, choice });
    else void model.apply(options.revision, choice.change);
  };
  const selectMode = (mode: number) => {
    if (mode === FAN_MODE_NOISELESS && quietLinked && quietChoice) choose(quietChoice);
    else {
      if (!profile?.modeRevision) return;
      const request = { mode, expectedRevision: profile.modeRevision, customRevision: mode === CUSTOM_FAN_MODE ? profile.custom?.revision ?? null : null };
      void model.setMode(request);
    }
  };
  const confirm = () => {
    if (!pending || !canConfirm || model.busy) return;
    setPending(null);
    void model.apply(pending.revision, pending.choice.change);
  };
  return <Surface as="section" variant="inset" className="ccc-cooling-strategy" aria-label="整机策略">
    {control && <p className="ccc-control-caption" role="status" aria-label="当前控制">{control}</p>}
    {profile && <div className="ccc-cooling-controls">
      <SettingRow className="ccc-cooling-mode" label="风扇模式" detail={customBlock && <p className="ccc-control-caption">{customBlock}</p>} field={
        <SegmentedControl label="风扇模式" balancedWrap value={String(profile.selectedMode)} disabled={disabled || !profile.modeRevision}
          busy={model.busy} onChange={value => selectMode(Number(value))}
          onReselect={value => { if (Number(value) === CUSTOM_FAN_MODE && profile.custom?.pending) selectMode(CUSTOM_FAN_MODE); }}
          options={modes.map(mode => ({
            value: String(mode.id), label: mode.label,
            tooltip: mode.id === CUSTOM_FAN_MODE && profile.custom?.pending ? "应用已保存的自定义曲线" : undefined,
            disabled: mode.id === CUSTOM_FAN_MODE && (!profile.custom || !!profile.customBlockedReason) ||
              mode.id === FAN_MODE_NOISELESS && !!quietDisabled,
          }))} />
      } />
      <FanOffsetControl profile={profile} active={active} disabled={disabled} busy={model.busy} onCommit={model.setOffset} />
    </div>}
    {profile?.blockedReason && <p className="ccc-control-caption">{profile.blockedReason}</p>}
    {(options || curveAction) && <div className="ccc-cooling-footer">
      {options && <CoolingOptions options={options} busy={model.busy} disallowed={choiceBlocked}
        custom={custom} onChoice={choose} />}
      {curveAction && <div className="ccc-setting-control">{curveAction}</div>}
    </div>}
    {pending && canConfirm && <CoolingConfirmation pending={pending} custom={custom}
      busy={model.busy} onCancel={() => setPending(null)} onConfirm={confirm} />}
  </Surface>;
}

function CoolingConfirmation({ pending, custom, busy, onCancel, onConfirm }: {
  pending: Pending; custom: boolean; busy: boolean; onCancel: () => void; onConfirm: () => void;
}) {
  const { choice } = pending;
  const { change, fanTarget } = choice;
  const target = fanTarget === "quiet" ? NOISELESS_FAN_LABEL : fanTarget === "auto" ? "自动" : null;
  return <Dialog title="确认散热策略" width="narrow" open onClose={onCancel} actions={<>
    <Button variant="secondary" onClick={onCancel}>取消</Button>
    <Button disabled={busy} onClick={onConfirm}>确认应用</Button>
  </>}>
    {target && <p>{custom ? "从自定义固件风扇曲线切换到" : "风扇切换到"}「{target}」。</p>}
    {(["turboFan", "dtt"] as const).map(key => change.values[key] !== null &&
      <p key={key}>{PERFORMANCE_OPTION_LABELS[key]} · {performanceState(change.values[key])}</p>)}
    {change.quietFan === "entertainmentOn" && <p>记住娱乐档的寂静偏好。</p>}
    {change.quietFan === "entertainmentOff" && <p>关闭娱乐档的寂静偏好。</p>}
  </Dialog>;
}
