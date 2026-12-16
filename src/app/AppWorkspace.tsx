import { lazy, Suspense, useEffect, useState } from "react";
import { PAGES, type PageId, type WorkspaceLocation } from "./navigation";
import { useControlModel } from "./useControlModel";
import { useHardwareMonitoring } from "./useHardwareHistory";
import { useSystemInventory } from "./useSystemOverview";
import { useWindowActivity } from "./useWindowActivity";
import type { PreferencesModel } from "./useAppPreferences";
import type { HotkeyNavigationRequest } from "../api/client";
import { ControlWorkspace } from "./ControlWorkspace";
import { SettingsWorkspace } from "./SettingsWorkspace";
import { Loading } from "../components/Loading";
import { WorkspaceActivity } from "../components/Dialog";

const PerformanceWorkspace = lazy(() => import("./PerformanceWorkspace").then(module => ({ default: module.PerformanceWorkspace })));
const DeviceConfigurationWorkspace = lazy(() => import("./DeviceConfigurationWorkspace").then(module => ({ default: module.DeviceConfigurationWorkspace })));
const KeyboardWorkspace = lazy(() => import("./KeyboardWorkspace").then(module => ({ default: module.KeyboardWorkspace })));
const PowerWorkspace = lazy(() => import("./PowerWorkspace").then(module => ({ default: module.PowerWorkspace })));
const PeripheralsWorkspace = lazy(() => import("./PeripheralsWorkspace").then(module => ({ default: module.PeripheralsWorkspace })));

export function AppWorkspace({ location, onNavigate, requestedProfile, fanRequest, preferences, navigationRequest, onNavigated }: {
  location: WorkspaceLocation; onNavigate: (location: WorkspaceLocation) => void;
  requestedProfile: { name: string } | null; preferences: PreferencesModel;
  fanRequest: number;
  navigationRequest: HotkeyNavigationRequest | null; onNavigated: (id: number) => Promise<boolean>;
}) {
  const { page, powerArea } = location;
  const [opened, setOpened] = useState<ReadonlySet<PageId>>(() => new Set([page]));
  useEffect(() => { setOpened(current => current.has(page) ? current : new Set([...current, page])); }, [page]);
  const model = useControlModel();
  const inventory = useSystemInventory(page === "dashboard", page === "performance");
  const visible = useWindowActivity();
  useHardwareMonitoring(visible && (page === "dashboard" || page === "performance"));
  const workspaces = {
    dashboard: page === "dashboard" && <ControlWorkspace active={visible} inventory={inventory} />,
    performance: <PerformanceWorkspace active={page === "performance"} model={model}
      fanRequest={fanRequest} cpuName={inventory?.cpu.name ?? null} />,
    graphics: <DeviceConfigurationWorkspace active={visible && page === "graphics"} model={model} navigationRequest={navigationRequest} onNavigated={onNavigated} />,
    keyboard: <KeyboardWorkspace active={visible && page === "keyboard"} model={model} navigationRequest={navigationRequest} onNavigated={onNavigated} />,
    power: <PowerWorkspace active={page === "power"} model={model} area={powerArea} requestedProfile={requestedProfile}
      onAreaChange={area => onNavigate({ ...location, page: "power", powerArea: area })} />,
    peripherals: <PeripheralsWorkspace active={visible && page === "peripherals"} />,
    settings: <SettingsWorkspace active={page === "settings"} model={preferences} />,
  };
  return <>{PAGES.filter(entry => entry.id === page || opened.has(entry.id)).map(entry => {
    const active = page === entry.id;
    return <WorkspaceActivity.Provider key={entry.id} value={active}>
      <div hidden={!active} className="ccc-page">
        <Suspense fallback={<Loading label={`正在加载${entry.title}…`} />}>
          {workspaces[entry.id]}
        </Suspense>
      </div>
    </WorkspaceActivity.Provider>;
  })}</>;
}
