import { useCallback, useEffect, useSyncExternalStore } from "react";
import { onHardwareMonitoring, updateHardwareMonitoring, toCommandError,
  type HardwareCapacity, type HardwareMonitoringUpdate, type HardwareSnapshot, type PlatformPower } from "../api/client";

export const MONITORING_HISTORY_MS = 5 * 60_000;
export const HARDWARE_HISTORY_GAP_MS = 5_000;
export const CPU_READING_MAX_AGE_MS = 2_500;
const STALE_MS = 3_000;
const measuredReading = (value: number | null | undefined) =>
  value != null && Number.isFinite(value) && value >= 0 ? value : null;

export function freshCpuReading(sample: HardwareSnapshot | null) {
  const reading = sample?.cpuUtility;
  if (!sample || !reading) return null;
  const age = sample.sampledAtMs - reading.sampledAtMs;
  return age >= 0 && age <= CPU_READING_MAX_AGE_MS ? reading : null;
}

/** 当前效用样本有效时优先取本次估算，仅频率缺失时沿用 2.5 秒内最近有效值。 */
export function cpuFrequencyReading(live: HardwareSnapshot | null, samples: readonly HardwareSnapshot[]): number | null {
  if (!live) return null;
  const current = freshCpuReading(live);
  if (!current) return null;
  const measured = measuredReading(current.clockMhz);
  if (measured !== null) return measured;
  for (let index = samples.length - 1; index >= 0; index--) {
    const reading = freshCpuReading(samples[index]);
    if (!reading) return null;
    const age = live.sampledAtMs - reading.sampledAtMs;
    if (age < 0 || age > CPU_READING_MAX_AGE_MS) return null;
    const frequency = measuredReading(reading.clockMhz);
    if (frequency !== null) return frequency;
  }
  return null;
}

interface History {
  live: HardwareSnapshot | null;
  samples: readonly HardwareSnapshot[];
  memoryCapacity: HardwareCapacity | null;
}
const emptyHistory: History = { live: null, samples: [], memoryCapacity: null };
const unavailablePlatformPower: PlatformPower = { kind: "unavailable" };
const emptyStatus = { connected: false, mode: null as number | null, fanOffline: false, gpuPaused: false,
  stale: false, error: null as string | null };
let history = emptyHistory;
let status = emptyStatus;
let previousArrival: number | undefined;
let request = Promise.resolve();
const listeners = new Set<() => void>();
let reconnect: (() => void) | undefined;

function publish() {
  for (const listener of listeners) listener();
}

function updateStatus(changes: Partial<typeof status>) {
  const changed = Object.keys(changes) as (keyof typeof status)[];
  if (changed.some(key => status[key] !== changes[key])) status = { ...status, ...changes };
}

function accept(update: HardwareMonitoringUpdate) {
  if (update.kind === "history") {
    history = { live: update.hardware[update.hardware.length - 1] ?? null,
      samples: update.hardware, memoryCapacity: update.memory };
  } else if (update.kind === "hardware") {
    const { sample, oldestSampledAtMs } = update;
    const retained = history.samples.filter(value => value.sampledAtMs >= oldestSampledAtMs
      && value.sampledAtMs < sample.sampledAtMs);
    history = { ...history, live: sample, samples: [...retained, sample] };
  } else {
    history = { ...history, memoryCapacity: update.capacity };
  }
  const live = update.kind === "memory" ? null : history.live;
  if (live) {
    previousArrival = performance.now();
    updateStatus({ connected: true, mode: live.oemPowerMode, fanOffline: !live.dchuAvailable,
      gpuPaused: live.nvidiaSuspended, stale: false, error: null });
  }
  publish();
  return live !== null;
}

function setDemand(active: boolean) {
  const next = request.then(() => updateHardwareMonitoring(active));
  request = next.catch(() => undefined);
  return next;
}

function connect() {
  let disposed = false, requested = false, off: (() => void) | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const fail = (error: unknown) => {
    if (disposed) return;
    clearTimeout(timer);
    updateStatus({ error: toCommandError(error).message });
    publish();
  };
  const expire = () => {
    if (disposed) return;
    if (history.live) {
      updateStatus({ stale: true });
      publish();
    } else fail("硬件采样未响应");
  };
  const arm = () => {
    clearTimeout(timer);
    const age = previousArrival === undefined ? 0 : performance.now() - previousArrival;
    if (age >= STALE_MS) expire();
    else timer = setTimeout(expire, STALE_MS - age);
  };
  const subscribe = async () => {
    // A mount immediately released in the same turn needs no native listener.
    await Promise.resolve();
    if (disposed) return;
    const stop = await onHardwareMonitoring(update => {
      if (!disposed && accept(update)) arm();
    });
    if (disposed) { stop(); return; }
    off = stop;
    requested = true;
    await setDemand(true);
  };
  void subscribe().catch(fail);
  arm();
  return () => {
    disposed = true;
    off?.();
    clearTimeout(timer);
    if (requested) void setDemand(false).catch(error => console.error("停止硬件监控失败", error));
  };
}

export function useHardwareMonitoring(active: boolean) {
  useEffect(() => {
    if (!active) return;
    let stop = connect();
    reconnect = () => { stop(); stop = connect(); };
    return () => {
      reconnect = undefined;
      stop();
    };
  }, [active]);
}

function useMonitoring<T>(active: boolean, snapshot: () => T, empty: T) {
  const subscribe = useCallback((listener: () => void) => {
    if (active) listeners.add(listener);
    return () => { listeners.delete(listener); };
  }, [active]);
  return useSyncExternalStore(subscribe, () => active ? snapshot() : empty);
}

export const useHardwareHistory = (active: boolean) => useMonitoring(active, () => history, emptyHistory);
export const useHardwareStatus = (active: boolean) => useMonitoring(active, () => status, emptyStatus);
export const usePlatformPower = (active: boolean) =>
  useMonitoring(active, () => history.live && !status.stale && status.error === null
    ? history.live.platformPower : unavailablePlatformPower, unavailablePlatformPower);
const gpuModel = (name: string | null | undefined) => name?.trim().replace(/^nvidia\s+/i, "").toLowerCase();
export function useTuningReadings(active: boolean, kind: "cpu" | "gpu", hardwareName: string | null, gpuId: string | null) {
  const sample = useMonitoring(active, () => !status.stale && status.error === null ? history.live : null, null);
  const samples = useMonitoring(active, () => !status.stale && status.error === null ? history.samples : emptyHistory.samples,
    emptyHistory.samples);
  if (kind === "cpu") {
    const power = sample?.cpuPackagePower;
    return {
      frequencyMhz: cpuFrequencyReading(sample, samples),
      powerW: measuredReading(power?.kind === "measured" ? power.watts : null),
    };
  }
  const gpu = sample?.nvidia;
  const expectedModel = gpuModel(hardwareName);
  if (!gpu || sample?.nvidiaSuspended || (gpuId && gpu.deviceUuid !== gpuId)
    || (expectedModel && gpuModel(gpu.name) !== expectedModel)) {
    return { frequencyMhz: null, powerW: null };
  }
  return { frequencyMhz: measuredReading(gpu.graphicsClockMhz), powerW: measuredReading(gpu.powerDrawW) };
}
export const retryHardwareMonitoring = () => reconnect?.();
