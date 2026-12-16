import { memo } from "react";
import { Surface } from "../Surface";
import type { HardwareCapacity, MemoryModule, SystemInventory } from "../../api/client";
import { HardwareCardHeader } from "./HardwareCardHeader";
import { HardwareArtwork } from "./HardwareArtwork";
import { TelemetryBackdrop } from "./TelemetryBackdrop";
import { FactList } from "../FactList";
import { formatCapacity, formatParameter } from "../../lib/format-parameters";
import { DetailsDialog } from "../DetailsDialog";
import { ParameterDescriptions } from "./ParameterHelp";
import { MEMORY_HELP, STORAGE_HELP } from "./parameterDescriptions";
import { MetricReadout } from "./MetricReadout";

interface CapacityValues {
  total: number;
  available: number;
  used: number;
  usedPercent: number;
}

function capacityValues(capacity: HardwareCapacity | null | undefined): CapacityValues | null {
  if (!capacity || !Number.isFinite(capacity.totalBytes) || !Number.isFinite(capacity.availableBytes)
    || capacity.totalBytes <= 0 || capacity.availableBytes < 0 || capacity.availableBytes > capacity.totalBytes) return null;
  const total = capacity.totalBytes, available = capacity.availableBytes;
  const used = total - available;
  return { total, available, used, usedPercent: used / total * 100 };
}

function MemoryUsage({ values, speedMts }: { values: CapacityValues | null; speedMts: number | null }) {
  return <div className="ccc-overview-metrics">
    <div className="ccc-overview-metric-grid">
      <MetricReadout compact label="已用内存" ariaLabel="内存已用容量" value={values?.used ?? null} unit="bytes" emptyText="未知" />
      <MetricReadout compact label="可用" value={values?.available ?? null} unit="bytes" emptyText="未知" />
      <MetricReadout compact label="总容量" value={values?.total ?? null} unit="bytes" emptyText="未知" />
      <MetricReadout compact label="频率" ariaLabel="内存频率" value={speedMts} unit="MT/s" emptyText="未知" />
    </div>
  </div>;
}

type StorageUsageLevel = "low" | "normal" | "moderate" | "elevated" | "warning" | "critical";

function storageUsageLevel(shownPercent: number): StorageUsageLevel {
  if (shownPercent >= 90) return "critical";
  if (shownPercent >= 80) return "warning";
  if (shownPercent >= 60) return "elevated";
  if (shownPercent >= 40) return "moderate";
  if (shownPercent >= 20) return "normal";
  return "low";
}

function StorageVolume({ volume }: { volume: NonNullable<SystemInventory["volumes"]>[number] }) {
  const values = capacityValues(volume.capacity);
  const shownPercent = values ? Math.round(values.usedPercent) : null;
  const level = shownPercent == null ? undefined : storageUsageLevel(shownPercent);
  const name = volume.label || "本地磁盘";
  return <li className="ccc-storage-volume" data-usage={level}>
    <TelemetryBackdrop color="var(--ccc-storage-ring)" />
    {values && <MetricReadout solid label="已用" ariaLabel={`${volume.mount} 使用量`}
      value={values.usedPercent} unit="%" maximum={100} />}
    <div className="ccc-storage-artwork"><HardwareArtwork kind="storage" /></div>
    <div className="ccc-storage-info">
      <h4><span>{name}</span> <span>({volume.mount})</span></h4>
      <span className="ccc-capacity-available">{values
        ? `${formatCapacity(values.available)} 可用 · 共 ${formatCapacity(values.total)}` : "容量未知"}</span>
    </div>
  </li>;
}

function memoryModuleValue(module: MemoryModule) {
  return [
    module.soldered ? "板载" : null,
    module.memoryType,
    module.capacityBytes == null ? null : formatCapacity(module.capacityBytes),
    module.configuredSpeedMts == null ? null : formatParameter(module.configuredSpeedMts, "MT/s"),
    module.manufacturer,
    module.partNumber,
  ].filter(Boolean).join(" · ") || "未知";
}

export const CapacityOverview = memo(function CapacityOverview({ inventory, memoryCapacity, reportedClockMhz, referenceClockMhz }: {
  inventory: SystemInventory | null; memoryCapacity: HardwareCapacity | null;
  reportedClockMhz: number | null; referenceClockMhz: number | null;
}) {
  const memory = capacityValues(memoryCapacity);
  const storage = inventory?.volumes;
  const volumes = storage ?? [];
  const speedMts = inventory?.memorySpeedMts ?? null;
  const slots = inventory?.memorySlots;
  return <div className="ccc-module-grid">
    <Surface as="section" variant="card" className="ccc-capacity-card" data-palette="memory" aria-label="系统内存概览">
      <HardwareCardHeader kind="memory" title="系统内存"
        reading={{ label: "当前内存使用率", value: memory?.usedPercent ?? null, unit: "%" }}>
        <DetailsDialog title="内存详细信息" label="内存详情">
          <FactList compact facts={[
            { label: "总容量", icon: "memory", value: formatCapacity(memory?.total) },
            { label: "已用容量", icon: "memory", format: memory ? "number" : undefined, value: formatCapacity(memory?.used) },
            { label: "可用容量", icon: "memory", value: formatCapacity(memory?.available) },
            { label: "内存频率", icon: "activity", format: speedMts == null ? undefined : "number", value: formatParameter(speedMts, "MT/s") },
            ...(reportedClockMhz == null ? [] : [{ label: "原厂报告频率", value: formatParameter(reportedClockMhz, "MHz") }]),
            ...(referenceClockMhz == null ? [] : [{ label: "原厂参考频率", value: formatParameter(referenceClockMhz, "MHz") }]),
            ...(slots ? [{ label: "已用内存插槽", value: `${slots.used}/${slots.total}` }] : []),
            ...(inventory?.memoryModules ?? []).map((module, index) => ({
              label: module.locator ?? `内存设备 ${index + 1}`,
              value: memoryModuleValue(module),
            })),
          ]} />
          <ParameterDescriptions items={MEMORY_HELP} />
        </DetailsDialog>
      </HardwareCardHeader>
      <MemoryUsage values={memory} speedMts={speedMts} />
    </Surface>
    <Surface as="section" variant="card" className="ccc-capacity-card ccc-storage-card" aria-label="本地存储概览">
      <TelemetryBackdrop color="var(--ccc-storage-ink)" fadeFromTop />
      <HardwareCardHeader kind="storage" title="本地存储">
        <DetailsDialog title="存储详细信息" label="存储详情">
          {volumes.map(volume => {
            const values = capacityValues(volume.capacity);
            return <section key={volume.mount} className="ccc-review-section">
              <h3>{volume.mount}</h3>
              <FactList compact facts={[
                { label: "卷标", icon: "storage", value: volume.label == null ? "未知" : volume.label || "未设置" },
                { label: "文件系统", icon: "logs", format: volume.fileSystem ? "code" : undefined, value: volume.fileSystem || "未知" },
                { label: "总容量", value: formatCapacity(values?.total) },
                { label: "已用容量", format: values ? "number" : undefined, value: formatCapacity(values?.used) },
                { label: "可用容量", value: formatCapacity(values?.available) },
              ]} />
            </section>;
          })}
          <ParameterDescriptions items={STORAGE_HELP} />
        </DetailsDialog>
      </HardwareCardHeader>
      {volumes.length ? <ul className="ccc-storage-volumes">
        {volumes.map(volume => <StorageVolume volume={volume} key={volume.mount} />)}
      </ul> : <p className="ccc-capacity-empty">{storage ? "暂无固定磁盘卷" : "容量未读取"}</p>}
    </Surface>
  </div>;
});
