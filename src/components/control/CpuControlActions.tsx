import { Button } from "../Button";
import { ConfigurationAction } from "../ConfigurationAction";
import { Loading } from "../Loading";
import { DiffPreview } from "./DiffPreview";
import type { CpuControlState } from "./usePowerControl";

export function CpuControlActions({ control, label, budgetBusy }: {
  control: CpuControlState; label: string; budgetBusy: boolean;
}) {
  const { profile, error, readError, busy, reviews } = control;
  const visibleReviews = reviews.filter(review => review.target === control.target);
  return <>
    {!profile && !error && <Loading label="正在读取…" />}
    {error && <p className="ccc-control-error" role="alert">{error}</p>}
    {readError !== null && <div className="ccc-tuning-scope">
      {profile && <span className="ccc-control-caption">显示上次读取的设置。</span>}
      <Button icon="refresh" variant="ghost" size="compact" disabled={busy} onClick={control.retry}>重试</Button>
    </div>}
    {profile && visibleReviews.map(({ target, items, apply }) => <ConfigurationAction key={target}
      label={`${target === "runtime" ? "立即应用" : "保存设置"} · ${label}`} revision={JSON.stringify([profile, items])}
      blocked={busy || readError !== null || (target === "runtime" && budgetBusy)} onConfirm={apply}>
      <DiffPreview items={items} />
    </ConfigurationAction>)}
  </>;
}
