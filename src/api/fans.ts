/** 风扇控制（对应 src-tauri/src/fanctl；写入语义与钳位见该模块）。 */
import { invoke } from "./client";
import type { OpResult } from "./shared";

export type FanId = "cpu" | "gpu1" | "gpu2" | "sys";
export const FAN_LABELS: Record<FanId, string> = { cpu: "CPU", gpu1: "GPU 1", gpu2: "GPU 2", sys: "系统" };
export interface RpmPoint { tempC: number; rpm: number; downTempC: number; downRpm: number }
export interface RpmCurve { maximumRpm: number; points: RpmPoint[] }
export interface RpmFan extends RpmCurve { id: FanId }
export interface StoredFanCheckpoint {
  curveTable: [number[] | null, number[] | null, number[] | null] | null;
  rpmPairs: { query: number; tables: [number[], number[]] }[] | null;
  fields: { offset: number; data: number[] }[];
  optionWritesMode?: boolean;
  mode: number;
  offsetRaw: number | null;
}

export interface CurvePoints {
  t1?: number;
  d1Pct?: number;
  t2: number;
  d2Pct: number;
  t3: number;
  d3Pct: number;
  t4?: number;
}

export interface FanPointSet extends CurvePoints {
  id: "cpu" | "gpu1" | "gpu2";
  present: boolean;
  t1: number;
  d1Pct: number;
  t4: number;
  d4Pct: number;
}

export interface FanProfile {
  modeRevision: string | null;
  modeError: string | null;
  curveKind: "twoPoint" | "rpmTable";
  rpmFans: RpmFan[];
  availableModes: number[];
  fanCount: number;
  customSupported: boolean;
  customBlockedReason: string | null;
  curveReadError: string | null;
  custom: { revision: string; saved: FanCurveChanges | null; pending: boolean } | null;
  customError: string | null;
  currentMode: number;
  selectedMode: number;
  offsetPct: number | null;
  offsetNeedsSave: boolean;
  offsetSlot: number | null;
  offsetBlockedReason: string | null;
  fans: FanPointSet[];
  warnings: string[];
  blockedReason: string | null;
}

export type FanCurveChanges =
  | { kind: "twoPoint"; curves: Partial<Record<FanPointSet["id"], CurvePoints>> }
  | { kind: "rpmTable"; curves: Partial<Record<FanId, RpmCurve>> };

export const NOISELESS_FAN_LABEL = "寂静模式";
export const FAN_MODE_AUTO = 0;
export const FAN_MODE_FULL_SPEED = 1;
export const FAN_MODE_NOISELESS = 8;
export const CUSTOM_FAN_MODE = 6;
export const FAN_MODES: ReadonlyArray<{ id: number; label: string }> = [
  { id: FAN_MODE_AUTO, label: "自动" },
  { id: FAN_MODE_FULL_SPEED, label: "全速" },
  { id: 5, label: "能效优先" },
  { id: CUSTOM_FAN_MODE, label: "自定义" },
  { id: FAN_MODE_NOISELESS, label: NOISELESS_FAN_LABEL },
];

export function fanModeLabel(id: number) {
  if (id === 2) return "静音";
  if (id === 7) return "固件档位 7";
  return FAN_MODES.find(mode => mode.id === id)?.label ?? "模式未知";
}

export const readFanProfile = (): Promise<FanProfile> => invoke("read_fan_profile");
export const saveCustomFanCurves = (expectedRevision: string, changes: FanCurveChanges): Promise<OpResult> =>
  invoke("save_custom_fan_curves", { expectedRevision, changes });
export interface FanModeRequest { mode: number; expectedRevision: string; customRevision: string | null }
export const setFanMode = (request: FanModeRequest): Promise<OpResult> => invoke("set_fan_mode", { request });
export const setFanOffset = (expected: { mode: number; slot: number | null; offsetPct: number },
  pct: number): Promise<OpResult> =>
  invoke("set_fan_offset", { request: { expected, pct } });
