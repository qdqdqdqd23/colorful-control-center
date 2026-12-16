import { Button } from "../components/Button";
import { GroupCard } from "../components/GroupCard";
import { Loading } from "../components/Loading";
import { OEM_POWER_MODES, type SystemInventory } from "../api/client";
import { HardwareReadings } from "../components/control/HardwareReadings";
import { PresetBackdrop, PresetScene } from "../components/control/PresetArtwork";
import { retryHardwareMonitoring, useHardwareHistory, useHardwareStatus } from "./useHardwareHistory";

function MonitoringStatus({ active }: { active: boolean }) {
  const { connected, error, stale, fanOffline, gpuPaused, mode } = useHardwareStatus(active);
  const connecting = !connected && !error;
  const state = stale ? "读数停滞" : !connected && error ? "监控不可用" : null;
  const tone = stale ? "ccc-control-caption is-warn" : error && !connected ? "ccc-control-error" : "ccc-control-caption";
  const reportedMode = stale ? null : mode;
  const name = reportedMode == null ? undefined : OEM_POWER_MODES[reportedMode];
  return <GroupCard aria-label="当前模式" className="ccc-preset-panel ccc-current-mode"
    description={(state || fanOffline || gpuPaused) && <div className="ccc-control-status">
      {state && <span className={tone}>{state}</span>}
      {fanOffline && <span className="ccc-control-caption is-warn">风扇通道离线</span>}
      {gpuPaused && <span className="ccc-control-caption">独显监控暂停</span>}
    </div>}
    actions={(error || stale) && <Button icon="refresh" variant="ghost" size="compact" type="button" onClick={retryHardwareMonitoring}>重试</Button>}>
    <PresetBackdrop mode={reportedMode ?? undefined} />
    <PresetScene mode={reportedMode ?? undefined} active={active}>
      <output className="ccc-preset-current">{name ? `${name}模式` : connecting ? <Loading embedded label="正在读取…" /> : "未知"}</output>
    </PresetScene>
  </GroupCard>;
}

interface ControlWorkspaceProps {
  active: boolean;
  inventory: SystemInventory | null;
}

export function ControlWorkspace({ active, inventory }: ControlWorkspaceProps) {
  if (!active) return null;
  return <div className="ccc-control" role="region" aria-label="概览">
    <MonitoringStatus active={active} />
    <OverviewReadings active={active} inventory={inventory} />
  </div>;
}

function OverviewReadings({ active, inventory }: ControlWorkspaceProps) {
  const { live, samples, memoryCapacity } = useHardwareHistory(active);
  const { stale, error } = useHardwareStatus(active);
  return <HardwareReadings live={live} samples={samples} inventory={inventory} memoryCapacity={memoryCapacity}
    readingsCurrent={!stale && error === null} />;
}
