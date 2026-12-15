import { useId, useState } from "react";
import { FAN_LABELS, type FanCurveChanges, type FanId, type FanProfile } from "../../api/client";
import { useHardwareHistory, useHardwareStatus } from "../../app/useHardwareHistory";
import { Button } from "../Button";
import { Dialog } from "../Dialog";
import { Surface } from "../Surface";
import { Tooltip } from "../Tooltip";
import { FanCurveEditor } from "./FanCurveEditor";
import { FanCurveSection } from "./FanCurveSection";
import { FanSpeedGauges } from "./FanSpeedGauges";
import { RpmCurveEditor } from "./RpmCurveEditor";
import { curveChange, resolveCurve, sameDraft } from "./curve";
import { sameRpmCurve } from "./rpmCurve";
import type { CoolingControl } from "./useCoolingControl";

type EditorProps = {
  model: CoolingControl;
  profile: FanProfile;
  active: boolean;
  onClose: () => void;
};

const fanIds = Object.keys(FAN_LABELS) as FanId[];

export function FanWorkspace({ profile, active }: Pick<EditorProps, "profile" | "active">) {
  const fans = profile.curveKind === "rpmTable" ? profile.rpmFans : profile.fans.filter(fan => fan.present);
  const { live, samples } = useHardwareHistory(active);
  const { stale } = useHardwareStatus(active);
  const ids = fanIds.filter(id => fans.some(fan => fan.id === id) ||
    samples.some(sample => sample.fan[id]?.rpm != null || sample.fan[id]?.tempC != null));
  return <Surface as="section" variant="plain" className="ccc-fan-workspace" aria-label="风扇实况">
    <FanSpeedGauges ids={ids} live={live} ratedFans={profile.rpmFans} samples={samples} stale={stale} active={active} />
  </Surface>;
}

function changeCurve<K extends FanId, T>(curves: Partial<Record<K, T>>, id: K, value: T | undefined) {
  const next = { ...curves };
  if (value === undefined) delete next[id];
  else next[id] = value;
  return next;
}

export function FanCurveConfiguration({ model, profile, active, onClose }: EditorProps) {
  const [source] = useState(() => profile);
  const revision = source.custom?.revision ?? "";
  const saved = source.custom?.saved;
  const [changes, setChanges] = useState<FanCurveChanges>(() => ({ kind: profile.curveKind, curves: {} }));
  const [saveError, setSaveError] = useState<string | null>(null);
  const fieldsId = useId();
  const [frontFan, setFrontFan] = useState<FanId | null>(null);
  const fieldId = (fan: FanId) => `${fieldsId}-${fan}`;
  const chooseFan = (fan: FanId) => {
    setFrontFan(fan);
    const fields = document.getElementById(fieldId(fan));
    fields?.focus({ preventScroll: true });
    fields?.scrollIntoView({ block: "nearest" });
  };
  const selection = { frontFan, fieldId, chooseFan };
  const rpm = changes.kind === "rpmTable";
  const twoPointFans = source.fans.filter(fan => fan.present);
  const fans = rpm ? source.rpmFans : twoPointFans;
  const changed = profile.custom?.revision !== revision;
  const editable = active && model.canEditCurves && !changed;
  const dirty = Object.keys(changes.curves).length > 0;
  const apply = async () => {
    if (!editable || !dirty || model.busy) return;
    setSaveError(null);
    if (await model.saveCurves(revision, changes, setSaveError)) onClose();
  };

  return <Dialog title="风扇曲线" width="wide" open={active} busy={model.writing} onClose={onClose}
    actions={<>
      <Button size="compact" variant="secondary" disabled={model.writing} onClick={onClose}>取消</Button>
      <Tooltip content="保存自定义曲线，选择「自定义」时写入固件">
        <Button size="compact" busy={model.writing} disabled={!editable || !dirty || model.busy} onClick={() => void apply()}>应用</Button>
      </Tooltip>
    </>}>
    {saveError || model.fanError ? <p role="alert" className="ccc-control-error">{saveError ?? model.fanError}</p> : null}
    {changed && !saveError && <p role="status" className="ccc-control-caption">风扇曲线配置已变化，请重新打开编辑。</p>}
    <div className="ccc-fan-curve-dialog-content">
      <FanCurveSection rpm={rpm} minTemp={0} fanCount={fans.length} selection={selection} onActivate={setFrontFan}>
        {layout => fans.map(fan => {
          const props = { ...layout, id: fan.id, source: revision, editable, busy: model.writing };
          if ("points" in fan && changes.kind === "rpmTable") {
            const savedCurve = saved?.kind === "rpmTable" ? saved.curves[fan.id] : undefined;
            const initial = savedCurve?.maximumRpm === fan.maximumRpm ? savedCurve : fan;
            return <RpmCurveEditor key={fan.id} {...props} current={fan}
              draft={changes.curves[fan.id] ?? initial} onChange={next => setChanges(previous => previous.kind === "rpmTable"
                ? { kind: "rpmTable", curves: changeCurve(previous.curves, fan.id, sameRpmCurve(initial, next) ? undefined : next) }
                : previous)} />;
          }
          if ("points" in fan || changes.kind !== "twoPoint") return null;
          const savedPoints = saved?.kind === "twoPoint" ? saved.curves[fan.id] : undefined;
          const initial = resolveCurve(fan, savedPoints);
          return <FanCurveEditor key={fan.id} {...props} current={resolveCurve(fan)}
            draft={resolveCurve(fan, changes.curves[fan.id] ?? savedPoints)}
            onChange={next => setChanges(previous => previous.kind === "twoPoint"
              ? { kind: "twoPoint", curves: changeCurve(previous.curves, fan.id, sameDraft(initial, next) ? undefined : curveChange(fan, next, savedPoints)) }
              : previous)} />;
        })}
      </FanCurveSection>
    </div>
  </Dialog>;
}
