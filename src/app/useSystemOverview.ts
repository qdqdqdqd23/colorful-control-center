import { useCallback, useEffect, useRef, useState } from "react";
import { useWindowActivity } from "./useWindowActivity";
import { readGpuDetails, readSystemInventory, type GpuDetails, type SystemInventory } from "../api/client";

const INVENTORY_INTERVAL_MS = 30_000;
const GPU_DETAILS_INTERVAL_MS = 5_000;

function useOverviewPolling<T>(active: boolean, interval: number | null, read: (first: boolean) => Promise<T>,
  record: (value: T | null) => void) {
  const inFlight = useRef<Promise<T> | null>(null);
  useEffect(() => {
    if (!active) return;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const refresh = async (first: boolean) => {
      // IPC 读取不能取消；重新进入页面须等待旧请求结束。
      if (inFlight.current) await inFlight.current.catch(() => undefined);
      if (disposed) return;
      const request = read(first);
      inFlight.current = request;
      try {
        const value = await request;
        if (!disposed) record(value);
      } catch (cause) {
        if (!disposed) {
          console.warn("系统概览读取失败", cause);
          record(null);
        }
      } finally {
        if (inFlight.current === request) inFlight.current = null;
        if (!disposed && interval !== null) timer = setTimeout(() => void refresh(false), interval);
      }
    };
    queueMicrotask(() => void refresh(true));
    return () => { disposed = true; clearTimeout(timer); };
  }, [active, interval, read, record]);
}

export function useSystemInventory(overview: boolean, tuning: boolean) {
  const visible = useWindowActivity();
  const [inventory, setInventory] = useState<SystemInventory | null>(null);
  const readInventory = useCallback((first: boolean) => readSystemInventory(overview && first), [overview]);
  const needsInventory = overview || (tuning && !inventory?.cpu.name);
  useOverviewPolling(visible && needsInventory, overview ? INVENTORY_INTERVAL_MS : null, readInventory, setInventory);
  return inventory;
}

export function useGpuDetails(connectionId: number) {
  const [details, setDetails] = useState<GpuDetails | null>();
  const readDetails = useCallback(() => readGpuDetails(connectionId), [connectionId]);
  useOverviewPolling<GpuDetails | null>(useWindowActivity(), GPU_DETAILS_INTERVAL_MS, readDetails, setDetails);
  return details;
}
