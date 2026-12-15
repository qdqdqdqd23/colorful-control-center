import type { RpmCurve } from "../../api/client";
import { clampInt } from "./curve";

export const sameRpmCurve = (left: RpmCurve, right: RpmCurve) => left.maximumRpm === right.maximumRpm &&
  left.points.length === right.points.length && left.points.every((point, index) => {
    const other = right.points[index];
    return point.tempC === other.tempC && point.rpm === other.rpm &&
      point.downTempC === other.downTempC && point.downRpm === other.downRpm;
  });

function roundEven(value: number) {
  const lower = Math.floor(value);
  return value - lower === 0.5 && lower % 2 === 0 ? lower : Math.round(value);
}

export function rpmPercent(curve: RpmCurve, index: number) {
  return roundEven(curve.points[index].rpm * 100 / curve.maximumRpm);
}

export function rpmLimits(curve: RpmCurve, index: number) {
  const { points, maximumRpm } = curve;
  const last = index === points.length - 1;
  const previous = points[index - 1]?.rpm ?? 0;
  const next = points[index + 1]?.rpm ?? maximumRpm;
  let min = Math.max(20, Math.floor(previous * 100 / maximumRpm));
  let max = Math.ceil(next * 100 / maximumRpm);
  if (roundEven(maximumRpm * min / 100) < previous) min++;
  if (roundEven(maximumRpm * max / 100) > next) max--;
  const current = rpmPercent(curve, index);
  return {
    temp: { min: index === 0 ? 0 : points[index - 1].tempC + 1, max: last ? 100 : points[index + 1].tempC - 1 },
    rpm: last ? { min: 100, max: 100 } : min <= max ? { min, max } : { min: current, max: current },
  };
}

export function moveRpmPoint(curve: RpmCurve, index: number, tempC: number, percent?: number): RpmCurve {
  const { maximumRpm, points } = curve;
  const limits = rpmLimits(curve, index);
  const temperature = clampInt(tempC, limits.temp.min, limits.temp.max);
  const target = percent === undefined ? undefined : clampInt(percent, limits.rpm.min, limits.rpm.max);
  const previous = points[index];
  const speed = target === undefined || target === rpmPercent(curve, index) && index !== points.length - 1
    ? previous.rpm : roundEven(maximumRpm * target / 100);
  if (temperature === previous.tempC && speed === previous.rpm) return curve;
  const edited = points.map((point, at) => at === index ? { tempC: temperature, rpm: speed } : point);
  return { maximumRpm, points: edited.map(({ tempC, rpm }, level) => ({
    tempC, rpm, downTempC: level === 0 ? 0 : edited[level - 1].tempC + 1, downRpm: rpm,
  })) };
}

export function rpmStepPath({ maximumRpm, points }: RpmCurve): string {
  if (points.length === 0) return "";
  const height = (rpm: number) => 100 - rpm * 100 / maximumRpm;
  return `M0,${height(points[0].rpm)} H${points[0].tempC} ` + points.slice(1)
    .map(point => `H${point.tempC} V${height(point.rpm)}`).join(" ") + " H100";
}
