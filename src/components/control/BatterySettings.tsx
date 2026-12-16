import { useEffect, useState, type ReactNode } from "react";
import { applyBatteryCharge, readBatteryProfile, type BatteryChargeState, type BatteryChargeValues, type BatteryProfile } from "../../api/client";
import { Button } from "../Button";
import { Select } from "../Select";
import { GroupCard, GroupHeading, SettingRow } from "../GroupCard";
import { Switch } from "../Switch";
import { BATTERY_TITLE, BatteryOverview, batteryPercent } from "./BatteryOverview";
import { useDeviceSettings } from "./useDeviceSettings";
import { EnergyPolicySettings } from "./EnergyPolicySettings";
import { BatteryCalibrationSettings } from "./BatteryCalibrationSettings";
import { TelemetryBackdrop } from "./TelemetryBackdrop";

const description = (value: BatteryChargeValues) => value.enabled ? `低于 ${value.start}% 开始，达到 ${value.stop}% 停止` : "充至满电";
const choices = (values: number[], current: number) => [...new Set([...values, current])].map(value => ({ value: String(value), label: value === 0 ? "未设置" : `${value}%` }));

export function BatterySettings({ active, revision: refreshRevision, onPolicyChanged, children }: {
  active: boolean; revision: number; onPolicyChanged: () => void; children: (batterySchedule: ReactNode) => ReactNode;
}) {
  const { profile, loaded, busy: chargeBusy, error, run, reread, refresh: refreshFacts } = useDeviceSettings(readBatteryProfile, active, refreshRevision, 5000);
  const [pending, setPending] = useState<{ revision: string; values: BatteryChargeValues } | null>(null);
  const [energyBusy, setEnergyBusy] = useState(false);
  const [calibrationBusy, setCalibrationBusy] = useState(false), [calibrationLocked, setCalibrationLocked] = useState(false);
  useEffect(onPolicyChanged, [calibrationLocked, onPolicyChanged]);
  const busy = chargeBusy || energyBusy || calibrationBusy;
  const charge = profile?.charge, power = profile?.power;
  const canWrite = power?.present === true && !!charge && !!profile?.revision && !profile.chargeLockReason && !calibrationLocked;
  const revision = profile?.revision;
  const editing = !!pending && pending.revision === revision;
  const values = editing ? pending.values : charge?.current;
  const update = (patch: Partial<BatteryChargeValues>) => {
    if (!canWrite || !charge || !revision || !values || busy) return;
    const next = { ...(patch.enabled === false ? charge.current : values), ...patch };
    if (next.enabled && (!charge.startValues.includes(next.start) || !charge.stopValues.includes(next.stop) || next.start >= next.stop)) {
      setPending({ revision, values: next });
      return;
    }
    setPending(null);
    if (JSON.stringify(next) !== JSON.stringify(charge.current)) void run(() => applyBatteryCharge(revision, next), "充电设置已回读");
  };
  return <>
    <GroupCard aria-label={BATTERY_TITLE} className="ccc-battery-stage">
      {active && <div className="ccc-battery-scene">
        <TelemetryBackdrop color="var(--ccc-battery-stage-ink)" />
        <div className="ccc-battery-tools">
          <Button icon="refresh" variant="ghost" size="icon-compact" aria-label="重新读取电池" disabled={busy} onClick={reread} />
        </div>
        <BatteryOverview profile={profile} loaded={loaded} />
        {error && <p className="ccc-control-error" role="alert">{error}</p>}
      </div>}
      <div className="ccc-battery-settings-band">
        {profile && charge && values
          ? <ChargeControls profile={profile} charge={charge} values={values} editing={editing} disabled={busy || !canWrite} onChange={update} />
          : profile && power?.present !== false && <div className="ccc-charge-board">
            <GroupHeading title="限制充电范围" level="h3" />
            <p className="ccc-control-caption">{profile.chargeUnavailableReason ?? "本机未提供充电保护功能。"}</p>
          </div>}
        <BatteryCalibrationSettings active={active} locked={chargeBusy || energyBusy} onChanged={refreshFacts}
          onBusy={setCalibrationBusy} onLocked={setCalibrationLocked} />
      </div>
    </GroupCard>
    {children(<EnergyPolicySettings active={active} revision={refreshRevision}
      locked={chargeBusy || calibrationBusy || calibrationLocked || power?.present !== true} onChanged={refreshFacts} onBusy={setEnergyBusy} />)}
  </>;
}

function ChargeControls({ profile, charge, values, editing, disabled, onChange }: {
  profile: BatteryProfile; charge: BatteryChargeState; values: BatteryChargeValues; editing: boolean;
  disabled: boolean; onChange: (patch: Partial<BatteryChargeValues>) => void;
}) {
  return <div className="ccc-charge-board">
    <div className="ccc-charge-controls">
      <SettingRow label="限制充电范围" detail={editing
        ? <span role="status" aria-label="当前充电策略">当前 · {description(charge.current)}</span>
        : description(charge.current)}>
        <Switch label="限制充电范围" checked={values.enabled} disabled={disabled} onChange={enabled => onChange({ enabled })} />
      </SettingRow>
      {values.enabled && <>
        <ChargeRange saved={charge.current} reading={batteryPercent(profile.power)} />
        <div className="ccc-charge-thresholds">
          <SettingRow label="开始充电"><Select label="开始充电阈值" size="compact"
            value={String(values.start)} options={choices(charge.startValues, values.start)}
            disabled={disabled} onChange={value => onChange({ start: Number(value) })} /></SettingRow>
          <SettingRow label="停止充电"><Select label="停止充电阈值" size="compact"
            value={String(values.stop)} options={choices(charge.stopValues, values.stop)}
            disabled={disabled} onChange={value => onChange({ stop: Number(value) })} /></SettingRow>
        </div>
      </>}
    </div>
    {editing && <p className="ccc-control-caption" role="status">开始值须低于停止值。阈值有效后自动生效。</p>}
    {profile.power?.present !== true && <p className="ccc-control-caption">未确认电池存在，请重新读取后操作。</p>}
    {profile.chargeLockReason && <p className="ccc-control-caption">{profile.chargeLockReason}</p>}
  </div>;
}

function ChargeRange({ saved, reading }: { saved: BatteryChargeValues; reading: number | null }) {
  const valid = saved.enabled && saved.start >= 0 && saved.start < saved.stop && saved.stop <= 100;
  const summary = valid ? `已设置 ${saved.start}%–${saved.stop}%` : "充电范围未设置";
  const label = reading === null ? summary : `${summary}，当前电量 ${reading}%`;
  return <svg className="ccc-charge-range" viewBox="0 0 100 12" preserveAspectRatio="none" role="img" aria-label={label}>
    <rect x="0" y="2" width="100" height="8" rx="3" fill="var(--ccc-chart-track)" />
    {valid && <rect data-charge-band="" x={saved.start} y="2" width={saved.stop - saved.start} height="8" rx="2"
      fill="var(--ccc-battery-stage-ink)" opacity=".65" />}
    {reading !== null && <line data-charge-reading="" x1={reading} x2={reading} y1="1" y2="11"
      stroke="var(--ccc-battery-stage-ink)" strokeWidth="2" vectorEffect="non-scaling-stroke" />}
  </svg>;
}
