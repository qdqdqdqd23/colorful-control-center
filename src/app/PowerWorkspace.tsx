import { WorkspaceActivity } from "../components/Dialog";
import { Tabs } from "../components/Tabs";
import { BatterySettings } from "../components/control/BatterySettings";
import { PowerProfilePolicy } from "../components/control/PowerProfilePolicy";
import { SupplyModeSettings } from "../components/control/SupplyModeSettings";
import { PlatformPower } from "../components/control/PlatformPower";
import { UsbPowerPolicy } from "../components/control/UsbPowerPolicy";
import { LanPolicy } from "../components/control/LanPolicy";
import { WindowsPowerPlans } from "../components/control/WindowsPowerPlans";
import { WindowsPowerRules } from "../components/control/WindowsPowerRules";
import type { HardwareWorkspaceProps } from "./useControlModel";
import { ProfilesWorkspace } from "./ProfilesWorkspace";
import { POWER_AREAS, type PowerArea } from "./navigation";
import { useWindowActivity } from "./useWindowActivity";

export function PowerWorkspace({ active, model, area, requestedProfile, onAreaChange }: HardwareWorkspaceProps & {
  area: PowerArea; requestedProfile: { name: string } | null; onAreaChange: (area: PowerArea) => void;
}) {
  const visible = useWindowActivity();
  return <div className="ccc-control" data-module-layout="power">
    <Tabs label="电源区域" value={area} onChange={onAreaChange} keepAlive tabs={POWER_AREAS.map(option => {
      const panelActive = active && option.value === area;
      return { ...option, content: <WorkspaceActivity.Provider value={panelActive}>
        {option.value === "settings" ? <PowerSettings active={visible && panelActive} model={model} />
          : <ProfilesWorkspace active={panelActive} requestedProfile={requestedProfile} onOpenRules={() => onAreaChange("settings")} />}
      </WorkspaceActivity.Provider> };
    })} />
  </div>;
}

function PowerSettings({ active, model }: HardwareWorkspaceProps) {
  const { deviceRevision, revisions, refreshAll, refreshSystemPolicy } = model;
  return <div className="ccc-control">
    <BatterySettings active={active} revision={deviceRevision} onPolicyChanged={refreshSystemPolicy}>{batterySchedule =>
      <WindowsPowerRules active={active} revision={revisions.mode} onChanged={refreshSystemPolicy}
        plans={<WindowsPowerPlans active={active} revision={revisions.mode} onPlanChanged={refreshSystemPolicy} />}
        batterySchedule={batterySchedule} />}
    </BatterySettings>
    <PowerProfilePolicy active={active} revision={deviceRevision} />
    <div className="ccc-module-grid" data-module-layout="adaptive">
      <SupplyModeSettings active={active} revision={deviceRevision} onSettled={refreshAll} />
      <PlatformPower active={active} revision={revisions.mode} />
    </div>
    <div className="ccc-module-grid" data-module-layout="pair">
      <UsbPowerPolicy active={active} revision={revisions.mode} />
      <LanPolicy active={active} revision={revisions.mode} />
    </div>
  </div>;
}
