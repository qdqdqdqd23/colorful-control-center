import { useContext, useId, type ReactNode } from "react";
import { WorkspaceActivity } from "../Dialog";
import { useWindowActivity } from "../../app/useWindowActivity";
import { GroupCard, GroupHeading } from "../GroupCard";

export function KeyboardLightingCard({ title, description, preview, level, actions, children }: {
  title: string;
  description?: ReactNode;
  preview?: ReactNode;
  level?: number | null;
  actions?: ReactNode;
  children?: ReactNode;
}) {
  const tint = useId();
  const selected = useContext(WorkspaceActivity);
  const visible = useWindowActivity();
  return <GroupCard aria-label={title} className="ccc-keyboard-panel">
    <div className="ccc-keyboard-stage">
      <svg className="ccc-keyboard-stage-tint" aria-hidden="true" viewBox="0 0 100 100" preserveAspectRatio="none">
        <defs><linearGradient id={tint} x2="100%" y2="70%">
          <stop stopColor="var(--ccc-lighting-stage-light)" />
          <stop offset="1" stopColor="var(--ccc-lighting-stage-shade)" />
        </linearGradient></defs>
        <rect width="100" height="100" fill={`url(#${tint})`} />
      </svg>
      <div className="ccc-keyboard-stage-head">
        <GroupHeading title={title} description={description} actions={<>
          {level !== undefined && <output className="ccc-keyboard-stage-level" aria-label="预览亮度">
            <strong className="ccc-mono">{level ?? "—"}</strong>{level !== null && "级"}
          </output>}
          {actions}
        </>} />
      </div>
      {selected && visible && preview}
    </div>
    {children && <div className="ccc-keyboard-control-edge">{children}</div>}
  </GroupCard>;
}
