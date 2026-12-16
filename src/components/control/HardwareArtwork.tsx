import { useContext, useId } from "react";
import { WorkspaceActivity } from "../Dialog";
import { ProcessorArtwork } from "./ProcessorArtwork";
import { GraphicsCardArtwork } from "./GraphicsCardArtwork";
import { MemoryArtwork, StorageArtwork } from "./ModuleArtwork";
import { HardwareMetalGradient } from "./HardwareMaterialArtwork";

export type HardwareKind = "cpu" | "gpu" | "memory" | "storage";

export function HardwareArtwork({ kind }: { kind: HardwareKind }) {
  const id = useId();
  if (!useContext(WorkspaceActivity)) return null;
  const metal = `${id}-metal`;
  return <svg className={`ccc-hardware-art is-${kind}`} viewBox="0 0 300 190" aria-hidden="true" focusable="false">
    {kind !== "storage" && <>
      <defs>
        <HardwareMetalGradient id={metal} />
        <filter id={`${id}-shadow`} x="-.2" y="-1" width="1.4" height="3"><feGaussianBlur stdDeviation="4" /></filter>
      </defs>
      <ellipse cx="150" cy="163" rx={kind === "cpu" ? 76 : 108} ry="7" fill="var(--ccc-hardware-art-shadow)" opacity=".15" filter={`url(#${id}-shadow)`} />
    </>}
    {kind === "cpu" && <ProcessorArtwork metal={metal} />}
    {kind === "gpu" && <GraphicsCardArtwork metal={metal} />}
    {kind === "memory" && <MemoryArtwork />}
    {kind === "storage" && <StorageArtwork />}
  </svg>;
}
