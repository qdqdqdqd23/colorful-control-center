import { useSyncExternalStore } from "react";
import { onWindowActivity } from "../api/client";

let nativeVisible = true;
const listeners = new Set<() => void>();
const active = () => nativeVisible && document.visibilityState === "visible";

function publish() {
  document.documentElement.dataset.windowActive = String(active());
  listeners.forEach(notify => notify());
}

function subscribe(notify: () => void) {
  listeners.add(notify);
  return () => { listeners.delete(notify); };
}

export function useWindowActivity() {
  return useSyncExternalStore(subscribe, active);
}

export function connectWindowActivity() {
  let disposed = false;
  let stop: (() => void) | undefined;
  document.addEventListener("visibilitychange", publish);
  publish();
  const connected = onWindowActivity(visible => {
    if (disposed) return;
    nativeVisible = visible;
    publish();
  }).then(off => {
    if (disposed) off();
    else stop = off;
  }).catch(error => console.error("窗口活动状态订阅失败", error));
  return { connected, disconnect() {
    disposed = true;
    document.removeEventListener("visibilitychange", publish);
    stop?.();
  } };
}
