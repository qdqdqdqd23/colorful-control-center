import { useCallback, useEffect, useRef, useState } from "react";
import { applyOemPerformanceOptions, CUSTOM_FAN_MODE, readFanProfile,
  readOemPerformanceOptions, saveCustomFanCurves, setFanMode, setFanOffset,
  type FanCurveChanges, type FanModeRequest, type FanProfile, type OemPerformanceChange, type OemPerformanceOptions, type OpResult } from "../../api/client";
import { useOemConflict } from "../OemConflictHost";
import { errText } from "./format";

type CoolingSource = "fan" | "options";
type Reading<T> = { value: T | null; error: string | null };
type ActionReadback<T> = { result: T; fan: FanProfile | null };
const empty = { value: null, error: null };

function readback<T>(previous: Reading<T>, result: PromiseSettledResult<T>): Reading<T> {
  return result.status === "fulfilled" ? { value: result.value, error: null }
    : { value: previous.value, error: errText(result.reason) };
}

export function useCoolingControl(active: boolean, revision: number, onSettled: (source: CoolingSource) => void) {
  const [{ fan, options }, setSnapshot] = useState<{ fan: Reading<FanProfile>; options: Reading<OemPerformanceOptions> }>({ fan: empty, options: empty });
  const [actionError, setActionError] = useState<string | null>(null);
  const [writing, setWriting] = useState(false);
  const [reading, setReading] = useState(false);
  const running = useRef(false);
  const generation = useRef(0);
  const pendingRead = useRef(false);
  const refreshAfterWrite = useRef(false);
  const profile = fan.value;
  const readValid = profile !== null && fan.error === null;
  const canEditCurves = readValid && !!profile.custom;
  const load = useCallback(async () => {
    const id = ++generation.current;
    pendingRead.current = true;
    setReading(true);
    const [fanResult, optionsResult] = await Promise.allSettled([readFanProfile(), readOemPerformanceOptions()]);
    if (id !== generation.current) return;
    pendingRead.current = false;
    setReading(false);
    setSnapshot(previous => ({ fan: readback(previous.fan, fanResult), options: readback(previous.options, optionsResult) }));
    return { fan: fanResult.status === "fulfilled" ? fanResult.value : null, options: optionsResult.status === "fulfilled" };
  }, []);
  useEffect(() => {
    if (!active) return;
    if (running.current) refreshAfterWrite.current = true;
    else void load();
  }, [active, revision, load]);
  const conflict = useOemConflict();
  const retry = () => { if (active && !running.current) { setActionError(null); void load(); } };
  const run = async <T extends OpResult>(source: CoolingSource | "curve", action: () => Promise<T>,
    reportError: (message: string) => void = setActionError) => {
    if (!active || running.current || pendingRead.current) return null;
    if (source === "fan" && (!readValid || profile.blockedReason) ||
        source === "curve" && !canEditCurves ||
        source === "options" && (!options.value || options.error || options.value.blockedReason)) return null;
    running.current = true;
    setWriting(true);
    try {
      const result = await action();
      if (!result.ok) throw new Error(result.message);
      const refreshed = await load();
      setActionError(null);
      if (!refreshed || !(source === "options" ? refreshed.options : refreshed.fan)) return null;
      return { result, fan: refreshed.fan };
    } catch (cause) {
      const message = errText(cause);
      await load();
      reportError(message);
      if (source === "options") conflict.review([message], retry);
      return null;
    } finally {
      running.current = false;
      setWriting(false);
      if (refreshAfterWrite.current) {
        refreshAfterWrite.current = false;
        void load();
      }
      if (source !== "curve") onSettled(source);
    }
  };
  return { profile, readValid, canEditCurves, fanError: fan.error, options, actionError, writing, busy: writing || reading, retry,
    apply: (expected: string, change: OemPerformanceChange) => run("options", () => applyOemPerformanceOptions(expected, change)),
    saveCurves: (expected: string, changes: FanCurveChanges, reportError: (message: string) => void) =>
      run("curve", () => saveCustomFanCurves(expected, changes), reportError),
    ...fanActions(profile, action => run("fan", action)),
  };
}

function fanActions(profile: FanProfile | null, run: <T extends OpResult>(action: () => Promise<T>) => Promise<ActionReadback<T> | null>) {
  return {
    setMode(request: FanModeRequest) {
      const { mode } = request;
      const custom = mode === CUSTOM_FAN_MODE;
      if (!profile?.availableModes.includes(mode) || custom && (!profile.custom || profile.customBlockedReason)) return;
      return run(() => setFanMode(request));
    },
    setOffset(offset: number) {
      if (profile?.offsetBlockedReason !== null || profile.offsetPct === null ||
          (offset === profile.offsetPct && !profile.offsetNeedsSave)) return null;
      const expected = { mode: profile.currentMode, slot: profile.offsetSlot, offsetPct: profile.offsetPct };
      return run(() => setFanOffset(expected, offset));
    },
  };
}

export type CoolingControl = ReturnType<typeof useCoolingControl>;
