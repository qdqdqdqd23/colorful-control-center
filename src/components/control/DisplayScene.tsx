import { useCallback, useState, type ReactNode } from "react";
import { applyDisplayBrightness, readDisplayBrightness, type DisplayBrightness, type DisplayProfile } from "../../api/client";
import { SettingRow } from "../GroupCard";
import { SegmentedControl } from "../SegmentedControl";
import { Select } from "../Select";
import { Slider } from "../Slider";
import { DisplayModeVisual } from "./DisplayModeVisual";
import { useDeviceSettings } from "./useDeviceSettings";

interface Draft { before: DisplayBrightness; index: number }
type Display = DisplayProfile["displays"][number];

export function DisplayScene({ display, displays, active, revision, disabled, refreshBlocked, onDisplay, onRefresh, rotation }: {
  display: Display; displays: readonly Display[]; active: boolean; revision: number;
  disabled: boolean; refreshBlocked: boolean; onDisplay: (device: string) => void;
  onRefresh: (frequency: number) => void; rotation: ReactNode;
}) {
  const device = display.current.device;
  const read = useCallback(() => readDisplayBrightness(device), [device]);
  const { profile, loaded, busy, error, run } = useDeviceSettings(read, active, revision, 4000);
  const [draft, setDraft] = useState<Draft | null>(null);
  const current = profile?.kind === "ready" ? profile.brightness : null;
  const preview = draft?.before ?? current;
  const index = draft?.index ?? current?.levels.indexOf(current.current) ?? 0;
  const brightness = preview?.levels[index];
  const unavailable = profile?.kind === "external" ? "请在外接显示器菜单中调节"
    : loaded ? "Windows 未提供内屏亮度调节" : "正在读取…";

  function commit(next: number) {
    if (!preview || disabled || busy) return;
    const target = preview.levels[next];
    if (target === undefined || target === preview.current) {
      setDraft(null);
      return;
    }
    setDraft({ before: preview, index: next });
    void run(() => applyDisplayBrightness({ device, panel: preview.panel, expectedCurrent: preview.current, target }))
      .finally(() => setDraft(null));
  }

  return <div className="ccc-display-board ccc-display-settings">
    {active && <DisplayModeVisual label={display.primary ? "当前主屏" : "当前显示器"} mode={display.current}
      readout="screen" brightness={brightness} />}
    <div className="ccc-display-controls">
      {displays.length > 1 && <SettingRow label="显示器">
        <Select label="显示器" value={device} disabled={disabled}
          options={displays.map((entry, index) => ({ value: entry.current.device,
            label: `${entry.primary ? "主屏" : `屏幕 ${index + 1}`} · ${entry.current.name}` }))} onChange={onDisplay} />
      </SettingRow>}
      <SettingRow label="刷新率">
        {display.frequencies.length > 0 ? <SegmentedControl label="目标刷新率" value={String(display.current.frequency)}
          options={display.frequencies.map(frequency => ({ value: String(frequency), label: `${frequency} Hz` }))}
          disabled={disabled || refreshBlocked} balancedWrap onChange={value => onRefresh(Number(value))} />
          : <span className="ccc-control-caption">没有可选刷新率</span>}
      </SettingRow>
      <SettingRow label="亮度">
        {preview ? <div className="ccc-display-brightness">
          <Slider aria-label="屏幕亮度" aria-valuetext={`${brightness}%`}
            min={0} max={preview.levels.length - 1} value={index} disabled={disabled} busy={busy}
            onChange={next => setDraft({ before: preview, index: next })}
            onCancel={() => setDraft(null)} onCommit={commit} />
          <span className="ccc-mono" aria-hidden="true">{brightness}%</span>
        </div> : !error && <span className="ccc-control-caption">{unavailable}</span>}
        {error && <p className="ccc-control-error" role="alert">{error}</p>}
      </SettingRow>
      {rotation}
    </div>
  </div>;
}
