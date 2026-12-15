import { useId, useState } from "react";
import type { FanProfile } from "../../api/client";
import { Button } from "../Button";
import { ScaleSlider } from "./ScaleSlider";
import type { CoolingControl } from "./useCoolingControl";
import { useFanEdit } from "./useFanEdit";

type Feedback = { message: string; source: string };

function offsetSource(profile: FanProfile) {
  return JSON.stringify([profile.modeRevision, profile.currentMode, profile.offsetSlot, profile.offsetPct]);
}

export function FanOffsetControl({ profile, active, disabled, busy, onCommit }: {
  profile: FanProfile; active: boolean; disabled: boolean; busy: boolean; onCommit: CoolingControl["setOffset"];
}) {
  const [feedback, setFeedback] = useState<Feedback | null>(null);
  if (!active && feedback) setFeedback(null);
  const source = offsetSource(profile);
  const description = useId();
  const current = profile.offsetPct;
  const detail = profile.offsetBlockedReason;
  const showDetail = detail && detail !== profile.blockedReason;
  const submit = async (target: number) => {
    if (current === null) return;
    setFeedback(null);
    const readback = await onCommit(target);
    if (readback?.fan) setFeedback({ message: readback.result.message, source: offsetSource(readback.fan) });
  };
  const offset = useFanEdit(source, current ?? 0, submit);
  const shownFeedback = active && feedback?.source === source ? feedback : null;
  return <div className="ccc-cooling-field">
    <ScaleSlider label="加速偏移" unit="%" min={0} max={100} magnetInterval={10} current={current ?? 0} draft={offset.value}
      describedBy={showDetail ? description : undefined} unavailable={current === null} disabled={disabled || detail !== null} busy={busy}
      onChange={value => offset.update(() => value)} onCommit={value => offset.commit(() => value)} onCancel={offset.cancel} />
    {showDetail && <p id={description} className="ccc-control-caption">{detail}</p>}
    {shownFeedback && <p role="status" className="ccc-control-caption">{shownFeedback.message}</p>}
    {profile.offsetNeedsSave && !detail && current !== null && <Button variant="secondary" size="compact"
      disabled={disabled || busy} onClick={() => void submit(current)}>保存当前偏移</Button>}
  </div>;
}
