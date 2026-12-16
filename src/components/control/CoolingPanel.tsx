import { useLayoutEffect, useRef, useState } from "react";
import { Icon } from "../Icon";
import { Loading } from "../Loading";
import { GroupCard } from "../GroupCard";
import { Button } from "../Button";
import { DetailsDialog } from "../DetailsDialog";
import { OemConflictAction } from "../OemConflictAction";
import { CoolingStrategy } from "./CoolingStrategy";
import { FanCurveConfiguration, FanWorkspace } from "./FanWorkspace";
import { useCoolingControl } from "./useCoolingControl";
import { ParameterDescriptions } from "./ParameterHelp";
import { FAN_HELP } from "./parameterDescriptions";

export function CoolingPanel({ active, visible, revision, onSettled }: {
  active: boolean; visible: boolean; revision: number; onSettled: (source: "fan" | "options") => void;
}) {
  const model = useCoolingControl(active && visible, revision, onSettled);
  const { profile } = model;
  const [editing, setEditing] = useState(false);
  const editButton = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef(false);
  if (editing && (!active || !profile?.customSupported)) setEditing(false);
  useLayoutEffect(() => {
    if (editing || !returnFocus.current || model.busy) return;
    returnFocus.current = false;
    if (active) editButton.current?.focus();
  }, [active, editing, model.busy]);
  const closeEditor = () => {
    returnFocus.current = active;
    setEditing(false);
  };
  const curveAction = profile?.customSupported && <Button ref={editButton} size="compact" variant="secondary"
    aria-haspopup="dialog" aria-expanded={editing} disabled={!model.canEditCurves || model.busy}
    onClick={() => setEditing(true)}>编辑曲线</Button>;
  const errors = [model.actionError, model.fanError, profile?.modeError, profile?.curveReadError, profile?.customError, model.options.error].filter(Boolean);
  const warnings = [...new Set([...(profile?.warnings ?? []), ...(model.options.value?.warnings ?? [])])];
  return (
    <GroupCard title="散热控制" className="ccc-cooling-card" aria-busy={model.busy || undefined}
      actions={<>
        {model.writing && <Loading embedded label="正在应用…" />}
          <DetailsDialog title="风扇说明与诊断">
            <section><h3>参数说明</h3><ParameterDescriptions items={FAN_HELP} /></section>
            {warnings.length > 0 && <section><h3>安全诊断</h3>
              {warnings.map(warning => <p key={warning} className="ccc-control-caption is-warn"><Icon name="warning" size={16} />{warning}</p>)}
            </section>}
          </DetailsDialog>
      </>}>
      {!!errors.length && <div role="alert" className="ccc-control-error">{[...new Set(errors)].join("；")}
        <Button icon="refresh" variant="ghost" size="compact" type="button" disabled={model.busy} onClick={model.retry}>重新读取</Button></div>}
      <OemConflictAction issues={[model.actionError, model.options.value?.blockedReason]} disabled={model.busy} onClosed={model.retry} />
      {model.fanError && profile && <p className="ccc-control-caption">风扇档位与偏移显示上次读数。</p>}
      {model.options.error && model.options.value && <p className="ccc-control-caption">预设选项显示上次读数。</p>}
      {profile || model.options.value ? <div className="ccc-cooling-layout">
        {profile && active && visible && <FanWorkspace profile={profile} active={active} />}
        <CoolingStrategy model={model} profile={profile} active={active && visible} curveAction={curveAction} />
      </div> : !errors.length && <Loading label="正在读取…" />}
      {editing && profile && <FanCurveConfiguration model={model} profile={profile} active={active} onClose={closeEditor} />}
    </GroupCard>
  );
}
