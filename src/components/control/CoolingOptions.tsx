import { useId } from "react";
import { Switch } from "../Switch";
import { PERFORMANCE_OPTION_LABELS, type OemPerformanceOptions } from "../../api/client";
import type { CoolingChoice } from "./cooling-choice";
import { optionChoice } from "./cooling-choice";

const { turboFan, dtt } = PERFORMANCE_OPTION_LABELS;

export function CoolingOptions({ options, busy, disallowed, custom, onChoice }: {
  options: OemPerformanceOptions; busy: boolean; disallowed: (choice: CoolingChoice) => boolean; custom: boolean;
  onChoice: (choice: CoolingChoice) => void;
}) {
  const { current, appliesInCurrentMode: applies, dttDriverAvailable: driver, currentMode } = options;
  const editable = currentMode === 2 || currentMode === 3;
  const choices = (["turboFan", "dtt"] as const).map(key => {
    const saved = current[key];
    const active = key === "turboFan" ? options.turboActive : options.dttActive;
    const choice = optionChoice(options, key, !saved, custom);
    const status = saved === null ? "未确认支持"
      : saved === active ? undefined
      : active ? "当前仍开启" : "尚未生效";
    return { key, saved, choice, status };
  });
  const quiet = currentMode === 3 ? options.quietFan : null;
  const quietChoice = quiet && optionChoice(options, "quietPreference", !quiet.enabled, custom);
  return <div className="ccc-cooling-options" role="group" aria-label="预设选项">
    <div className="ccc-cooling-option-list">
      {choices.map(({ key, saved, choice, status }) => <CoolingOption key={key} label={PERFORMANCE_OPTION_LABELS[key]}
        status={status} checked={saved === true} disabled={disallowed(choice)}
        busy={busy} onChange={() => onChoice(choice)} />)}
      {quiet && quietChoice && <CoolingOption label="娱乐档寂静偏好"
        checked={quiet.enabled} disabled={disallowed(quietChoice)} busy={busy}
        onChange={() => onChoice(quietChoice)} />}
    </div>
    {!editable && <p className="ccc-control-caption">在娱乐或性能模式下可修改{turboFan}和{dtt}。</p>}
    {editable && !applies && choices.some(choice => choice.saved !== null) &&
      <p className="ccc-control-caption">此设备可在娱乐档保存{turboFan}和{dtt}偏好，切换到性能档后应用。</p>}
    {applies && driver !== true && current.dtt !== null && <p className="ccc-control-caption">
      {driver === false ? `${dtt}驱动未就绪，暂时无法开启。` : `驱动状态未确认，暂时无法开启${dtt}。`}
      {options.dttActive && `更改关联的风扇选项前，请确认驱动或关闭${dtt}。`}
    </p>}
    {applies && currentMode === 2 && custom && current.turboFan !== null &&
      <p className="ccc-control-caption">退出自定义固件风扇曲线后可修改{turboFan}。</p>}
    {options.blockedReason && <p className="ccc-control-caption">{options.blockedReason}</p>}
  </div>;
}

function CoolingOption({ label, status, checked, disabled, busy, onChange }: {
  label: string; status?: string; checked: boolean;
  disabled: boolean; busy: boolean; onChange: () => void;
}) {
  const statusId = useId();
  return <div className="ccc-cooling-option">
    <div>
      <strong>{label}</strong>
      {status && <p id={statusId} className="ccc-control-caption">{status}</p>}
    </div>
    <Switch label={label} describedBy={status ? statusId : undefined} checked={checked}
      disabled={disabled} busy={busy} onChange={onChange} />
  </div>;
}
