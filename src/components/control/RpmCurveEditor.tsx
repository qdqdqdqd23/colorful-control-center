import { Select } from "../Select";
import { useState } from "react";
import type { RpmCurve } from "../../api/client";
import { PointNumber } from "./CurvePointInputs";
import { FanCurveSeries, type FanEditorProps } from "./FanCurveSection";
import { FirmwareCurveHandle } from "./FirmwareCurveHandle";
import { useCurveDraft } from "./useCurveDraft";
import { moveRpmPoint, rpmLimits, rpmPercent, rpmStepPath, sameRpmCurve } from "./rpmCurve";

interface Props extends FanEditorProps {
  current: RpmCurve;
  draft: RpmCurve;
  onChange: (curve: RpmCurve) => void;
}

export function RpmCurveEditor({ source, current, draft, editable, busy, onChange, plotRef, ...series }: Props) {
  const [selected, select] = useState(0);
  const edit = useCurveDraft(draft, onChange);
  const { maximumRpm, points } = draft;
  const limits = rpmLimits(draft, selected), point = points[selected];
  const changeTemp = (value: number) => (before: RpmCurve) => moveRpmPoint(before, selected, value);
  const changeRpm = (value: number) => (before: RpmCurve) => moveRpmPoint(before, selected, before.points[selected].tempC, value);
  const differs = !sameRpmCurve(current, draft);
  const fields = <>
    <p className="ccc-control-caption">最大转速 {maximumRpm} RPM · 当前级 {point.rpm} RPM</p>
    <div className="ccc-curve-point ccc-rpm-inputs" role="group" aria-label="RPM 曲线数值">
      <label className="ccc-curve-number">级别<Select size="compact" value={String(selected)} label="选择 RPM 级别"
        disabled={!editable} busy={busy}
        options={points.map((_, index) => ({ value: String(index), label: `第 ${index + 1} 级` }))}
        onChange={value => select(Number(value))} /></label>
      <PointNumber key={`temp${selected}`} label="温度 °C" name="RPM 温度" value={point.tempC} {...limits.temp}
        disabled={!editable} busy={busy} onChange={value => edit.update(changeTemp(value))} onCommit={value => edit.commit(changeTemp(value))} onCancel={edit.cancel} />
      <PointNumber key={`rpm${selected}`} label="目标转速 %" name="RPM 转速" value={rpmPercent(draft, selected)} {...limits.rpm}
        disabled={!editable || selected === points.length - 1 && point.rpm === maximumRpm} busy={busy} onChange={value => edit.update(changeRpm(value))}
        onCommit={value => edit.commit(changeRpm(value))} onCancel={edit.cancel} />
    </div>
  </>;
  return <FanCurveSeries {...series} startTemp={0} draftPath={rpmStepPath(draft)}
    currentPath={differs ? rpmStepPath(current) : undefined} fields={fields}>
    {points.map((point, index) => {
      const bounds = rpmLimits(draft, index);
      return <FirmwareCurveHandle key={index} source={source} plotRef={plotRef} plotMin={series.minTemp} rpmIndex={index}
        selected={selected === index} disabled={!editable} busy={busy} onSelect={() => select(index)}
        x={point.tempC} y={100 - point.rpm * 100 / maximumRpm} temp={point.tempC} tempLimits={bounds.temp} targetLimits={bounds.rpm}
        label={`第 ${index + 1} 级温度与转速`} valueText={`${point.tempC}°C，最大转速的 ${rpmPercent(draft, index)}%`}
        onMove={(temp, rpm) => edit.update(before => moveRpmPoint(before, index, temp, rpm))}
        onStep={(dt, dr) => edit.update(before => moveRpmPoint(before, index, before.points[index].tempC + dt, dr ? rpmPercent(before, index) + dr : undefined))}
        onCommit={() => edit.commit()} onCancel={edit.cancel} />;
    })}
  </FanCurveSeries>;
}
