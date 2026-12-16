import { useContext, useId, type ReactNode } from "react";
import { WorkspaceActivity } from "../Dialog";

export function HardwareMetalGradient({ id }: { id: string }) {
  return <linearGradient id={id} x1="0" y1="0" x2=".8" y2="1">
    <stop stopColor="var(--ccc-hardware-art-highlight)" />
    <stop offset=".3" stopColor="var(--ccc-hardware-art-metal)" />
    <stop offset=".55" stopColor="var(--ccc-hardware-art-highlight)" />
    <stop offset="1" stopColor="var(--ccc-hardware-art-metal-shade)" />
  </linearGradient>;
}

export interface MaterialPaint {
  metal: string;
  face: string;
  glass: string;
  shadow: string;
}

export function HardwareMaterialArtwork({ className, viewBox, palette, device, state, children }: {
  className: string;
  viewBox: string;
  palette?: "quiet" | "eco" | "performance";
  device?: "touchpad" | "microphone" | "airplane";
  state?: string;
  children: (paint: MaterialPaint) => ReactNode;
}) {
  const id = useId();
  if (!useContext(WorkspaceActivity)) return null;
  const metal = `${id}-metal`, face = `${id}-face`, glass = `${id}-glass`, shadow = `${id}-shadow`;
  return <svg className={`ccc-material-art ${className}`} viewBox={viewBox} aria-hidden="true" focusable="false"
    data-preset-palette={palette} data-device-illustration={device} data-device-state={state}>
    <defs>
      <HardwareMetalGradient id={metal} />
      <linearGradient id={face} x1="0" y1="0" x2=".86" y2="1">
        <stop stopColor="var(--material-light)" />
        <stop offset=".46" stopColor="var(--material-mid)" />
        <stop offset="1" stopColor="var(--material-low)" />
      </linearGradient>
      <linearGradient id={glass} x1="0" y1="0" x2=".84" y2="1">
        <stop stopColor="var(--material-low)" />
        <stop offset=".63" stopColor="var(--material-deep)" />
        <stop offset="1" stopColor="var(--ccc-hardware-art-black)" />
      </linearGradient>
      <radialGradient id={shadow}>
        <stop stopColor="var(--ccc-hardware-art-shadow)" stopOpacity=".27" />
        <stop offset="1" stopColor="var(--ccc-hardware-art-shadow)" stopOpacity="0" />
      </radialGradient>
    </defs>
    {children({ metal: `url(#${metal})`, face: `url(#${face})`, glass: `url(#${glass})`, shadow: `url(#${shadow})` })}
  </svg>;
}
