import { Icon } from "../Icon";
import type { ProfileSettings, ProfileGpuPowerReview } from "../../api/client";
import { Surface } from "../Surface";
import { FactList } from "../FactList";

const state = (enabled: boolean) => enabled ? "开启" : "关闭";
export function ProfileGpuPowerPreview({ target, review }: { target: ProfileSettings["gpuPower"]; review: ProfileGpuPowerReview | null }) {
  if (!target) return null;
  const { values } = target;
  const value = (key: "enabled" | "automaticPowerOff") => review
    ? `${state(review.before[key])} → ${state(values[key])}` : `目标${state(values[key])}`;
  return <Surface as="section" variant="group" className="ccc-profile-device" aria-label="档案独显电源">
    <div className="ccc-profile-values"><h3 className="ccc-icon-title"><Icon name="gpu" />独显电源</h3><strong>{target.name}</strong>
      <span className="ccc-rule-heading"><Icon name={values.enabled ? "gpu" : "shutdown"} />{values.enabled ? "开启独显 → 核对调校能力" : "关断独显"}</span>
      {!values.enabled && <span className="ccc-control-caption is-warn">GPU监控与调校暂停</span>}
    </div>
    <FactList compact facts={[{ label: "独显节点", value: value("enabled") }, { label: "自动关断策略", value: value("automaticPowerOff") }]} />
  </Surface>;
}
