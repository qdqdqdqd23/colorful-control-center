import { useId } from "react";
import { FAN_LABELS, type CurvePoints, type FanId, type ProfileSettings } from "../../api/client";
import { SeriesGradient } from "../SeriesGradient";
import { rpmStepPath } from "../control/rpmCurve";
import { sameProfileValue } from "./profile-differences";

function firmwareCurve(id: string, points: CurvePoints, live: ProfileSettings | null) {
  const observed = live?.fanCurves?.[id as FanId];
  const t1 = points.t1 ?? observed?.t1;
  const d1Pct = points.d1Pct ?? observed?.d1Pct;
  const t4 = points.t4 ?? observed?.t4;
  const start = t1 !== undefined && d1Pct !== undefined ? `M${t1},${100 - d1Pct} L` : "M";
  return {
    id, kind: "twoPoint", unit: "风扇强度", points: { ...points, t1, d1Pct, t4 },
    path: `${start}${points.t2},${100 - points.d2Pct} L${points.t3},${100 - points.d3Pct}`,
  };
}

function curves(settings: ProfileSettings | null, live: ProfileSettings | null = null) {
  if (!settings) return [];
  return [
    ...Object.entries(settings.fanCurves ?? {}).map(([id, points]) => firmwareCurve(id, points, live)),
    ...Object.entries(settings.fanRpmCurves ?? {}).map(([id, points]) => ({
      id, kind: "rpm", unit: "最大转速百分比", points, path: rpmStepPath(points),
    })),
  ];
}

export function ProfileCurves({ settings, before, emptyMessage }: {
  settings: ProfileSettings; before?: ProfileSettings | null; emptyMessage?: string;
}) {
  const prefix = useId();
  const current = curves(before ?? null);
  const plots = curves(settings, before ?? null).flatMap(target => {
    const sameKind = current.find(item => item.id === target.id && item.kind === target.kind);
    return sameKind && sameProfileValue(sameKind.points, target.points) ? [] : [{ target, current: sameKind }];
  });
  if (!plots.length) return emptyMessage ? <p className="ccc-control-caption">{emptyMessage}</p> : null;
  return <div className="ccc-profile-curves">{plots.map(({ target, current }) => {
    const label = FAN_LABELS[target.id as FanId];
    const description = before === undefined ? "档案曲线" : current ? "当前与档案曲线" : "档案曲线 · 当前无可比曲线";
    const gradient = `${prefix}-${target.kind}-${target.id}`;
    const paint = `url(#${gradient})`;
    const targetEnd = "t4" in target.points ? target.points.t4 : undefined;
    const currentEnd = current && "t4" in current.points ? current.points.t4 : undefined;
    const endLabel = currentEnd !== undefined && currentEnd !== targetEnd ? `${currentEnd} → ${targetEnd}` : targetEnd;
    return <figure key={gradient} data-palette={`profile-fan-${target.id}`}>
      <figcaption><strong>{label}</strong><span>{target.unit}{targetEnd !== undefined && ` · 终点 ${endLabel}°C`}</span></figcaption>
      <svg viewBox="0 0 100 100" preserveAspectRatio="none" role="img" aria-label={`${label} ${description}`}>
        <defs><SeriesGradient id={gradient} gradientUnits="userSpaceOnUse" x2="100" /></defs>
        <path className="ccc-trend-grid" d="M0 0H100 M0 25H100 M0 50H100 M0 75H100 M0 100H100"
          vectorEffect="non-scaling-stroke" aria-hidden="true" />
        {current && <path className="ccc-profile-curve-current" d={current.path} vectorEffect="non-scaling-stroke" />}
        <path className="ccc-profile-curve-target" d={target.path} stroke={paint} vectorEffect="non-scaling-stroke" />
      </svg>
      <div className="ccc-profile-curve-axis" aria-hidden="true"><span>0°C</span><span>100°C / 100%</span></div>
      {before !== undefined && <div className="ccc-profile-curve-key">
        {current ? <><span data-curve="current">当前</span><span>
          <svg viewBox="0 0 100 2" preserveAspectRatio="none" aria-hidden="true">
            <defs><SeriesGradient id={`${gradient}-key`} gradientUnits="userSpaceOnUse" x2="100" /></defs>
            <path className="ccc-profile-curve-target" d="M0 1H100" stroke={`url(#${gradient}-key)`} vectorEffect="non-scaling-stroke" />
          </svg>档案</span></> : description}
      </div>}
    </figure>;
  })}</div>;
}
