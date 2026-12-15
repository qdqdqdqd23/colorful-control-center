import { FactList, FactStatus } from "../FactList";
import { GroupCard, SettingRow } from "../GroupCard";
import { Loading } from "../Loading";
import { ProfileModeAuthorization, ProfileModeExecutionNotes } from "../profiles/ProfileModeAuthorization";
import type { PowerPolicyRecord } from "../../api/client";
import { useProfileApplicationState } from "../../app/profile-application";
import { Button } from "../Button";
import { Switch } from "../Switch";
import { ConfigurationAction } from "../ConfigurationAction";
import { DetailsDialog } from "../DetailsDialog";
import { OemConflictAction } from "../OemConflictAction";
import { ConfirmButton } from "../ConfirmButton";
import { Select } from "../Select";
import { ProfilePreview } from "../profiles/ProfilePreview";
import { POWER_RULES, usePowerProfilePolicy } from "./usePowerProfilePolicy";
import { StartupProfilePicker } from "./StartupProfilePicker";
import { useStartupProfile } from "./useStartupProfile";

const EDIT_RULES = "配置档案规则";

export function PowerProfilePolicy({ active, revision }: { active: boolean; revision: number }) {
  const startup = useStartupProfile(active);
  const policy = usePowerProfilePolicy(active, revision);
  const { report } = useProfileApplicationState();
  const displayConfirmationPending = !!report?.pending;
  const { view } = policy;
  const automatic = view?.record;
  const blocked = !!view?.configurationError || view?.resetRevision != null;
  const state = blocked ? "自动档案不可用" : automatic?.enabled
    ? view?.paused ? "自动档案已暂停" : "自动档案已启用"
    : automatic ? "自动档案已关闭" : view || policy.error ? "自动档案状态未知" : "正在读取";
  const displayName = (name: string | null, reading: boolean) => name === null ? reading ? "正在读取" : "未知" : name || "不应用档案";
  const notices = Array.from(new Set([startup.notice, policy.profileNotice].filter(Boolean)));
  return <GroupCard title="档案应用"
    actions={<FactStatus tone={automatic?.enabled && !view?.paused && !blocked ? "success" : "neutral"}>{state}</FactStatus>}>
    <FactList label="当前档案规则" layout="cards" compact facts={[
      { label: "启动时", value: displayName(startup.saved, !startup.ready) },
      ...POWER_RULES.map(({ key, label }) => ({
        label, value: displayName(automatic ? automatic[key]?.profile ?? "" : null, !view && !policy.error),
      })),
    ]} />
    {startup.lastRun && <p className="ccc-control-caption" role="status">{startup.lastRun}</p>}
    {view?.pending && <p className="ccc-control-caption" role="status">等待供电稳定或当前档案结束</p>}
    {notices.map(notice => <p key={notice} className="ccc-control-caption is-warn" role="status">{notice}</p>)}
    {Array.from(new Set([startup.error, policy.error, view?.configurationError, view?.listenerError, view?.lastIssue].filter(Boolean)))
      .map(issue => <p key={issue} className="ccc-control-error" role="alert">{issue}</p>)}
    <div className="ccc-actions ccc-power-actions ccc-module-control-end">
      {displayConfirmationPending
        ? <Button icon="edit" variant="secondary" size="compact" disabled>{EDIT_RULES}</Button>
        : <DetailsDialog title={EDIT_RULES} icon="edit" editor busy={startup.busy || policy.busy}>
          <div className="ccc-detail-stack ccc-power-profile-editor">
            <StartupProfilePicker model={startup} />
            <AutomaticProfileRules model={policy} />
          </div>
        </DetailsDialog>}
    </div>
  </GroupCard>;
}

function AutomaticProfileRules({ model: p }: { model: ReturnType<typeof usePowerProfilePolicy> }) {
  const { view } = p;
  const reading = !view && !p.error;
  const status = view?.paused && view.record?.enabled ? "已暂停" : null;
  const currentIssues = [p.error, view?.configurationError, view?.listenerError];
  const issues = Array.from(new Set([...currentIssues, view?.lastIssue].filter(Boolean)));
  const unavailableRules = POWER_RULES.map(rule => {
    const { error, selection } = p.choices[rule.key];
    return { ...rule, issues: [error, selection?.modeError, selection?.displayError, selection?.gpuPowerError, selection?.graphicsModeError].filter((issue): issue is string => !!issue) };
  }).filter(rule => rule.issues.length > 0);
  const savedRules = !!view?.record && POWER_RULES.some(rule => view.record?.[rule.key]);
  const canEnable = savedRules && !!view?.route && !view.listenerError;
  const blocked = !view?.record || !!view.configurationError;
  return <section aria-label="供电与唤醒档案">
    <SettingRow className="ccc-power-setting" label="启用自动档案" detail={reading ? <Loading embedded label="正在读取…" />
      : status && <span role="status">{status}</span>}>
      <Switch label="启用自动档案" checked={!!view?.record?.enabled}
        disabled={p.busy || blocked || !view?.record?.enabled && (!canEnable || !!p.staleRules.length)} onChange={enabled => void p.toggle(enabled)} />
    </SettingRow>
    {view?.pending && <p className="ccc-control-caption" role="status">等待供电稳定或当前档案结束</p>}
    {p.profileNotice && <p className="ccc-control-caption is-warn" role="status">{p.profileNotice}</p>}
    {issues.map(issue => <p key={issue} className="ccc-control-error" role="alert">{issue}</p>)}
    {issues.length > 0 && <div className="ccc-actions">
      <Button icon="refresh" variant="secondary" size="compact" disabled={p.busy} onClick={() => void p.reread()}>重新读取并暂停</Button>
    </div>}
    <OemConflictAction issues={[...currentIssues, ...unavailableRules.flatMap(rule => rule.issues)]}
      disabled={p.busy} onClosed={p.refreshAfterExit} />
    {view?.record && !savedRules && <p className="ccc-control-caption">保存一条规则后可开启自动档案。</p>}
    <PolicyFields model={p} unavailable={unavailableRules} />
    {(view?.active || view?.paused && view.record?.enabled || view?.resetRevision) && <div className="ccc-power-setting-actions">
      {view.active &&
        <Button icon="pause" variant="secondary" size="compact" disabled={p.busy}
          onClick={() => void p.pause()}>暂停自动应用</Button>}
      {view.paused && view.record?.enabled && <Button icon="play" variant="secondary" size="compact" disabled={p.busy || blocked || !canEnable || !!p.staleRules.length}
        onClick={() => void p.toggle(true)}>继续自动应用</Button>}
      {view.resetRevision && <ConfirmButton icon="delete" key={view.resetRevision} label="清除不可用规则" confirmLabel="清除规则并停用"
        busy={p.busy} onConfirm={p.reset} />}
    </div>}
    <ConfigurationAction label="供电与唤醒档案" applyLabel={p.request?.enabled && view?.paused ? "保存规则并继续自动应用" : "保存自动档案规则"}
      revision={JSON.stringify([p.request, view?.paused])} disabled={p.busy || blocked || !p.request || (!p.edited && !p.staleRules.length) || !!p.request?.enabled && !canEnable}
      onConfirm={p.save}>
      {p.request?.enabled && <p>新规则从下次触发时生效。</p>}
      <PolicyTargets model={p} />
    </ConfigurationAction>
    <ConfigurationAction label="供电与唤醒档案" revision={JSON.stringify([view?.record, view?.initial])} restore
      disabled={p.busy || !view?.initial || !view.record || !!view.configurationError} onConfirm={p.restore}>
      <SavedRules record={view?.initial ?? null} />
      <p>恢复后暂停自动应用，设备现值保留。</p>
    </ConfigurationAction>
  </section>;
}

function PolicyFields({ model: p, unavailable }: {
  model: ReturnType<typeof usePowerProfilePolicy>; unavailable: { key: (typeof POWER_RULES)[number]["key"]; issues: string[] }[];
}) {
  return <div className="ccc-power-subsettings">{POWER_RULES.map(rule => {
    const name = p.draft[rule.key];
    const options = [{ value: "", label: "不应用档案" }, ...p.profiles.map(profile => ({ value: profile.name, label: profile.name }))];
    if (name && !options.some(option => option.value === name)) options.push({ value: name, label: `${name}（不可读取）` });
    const blocked = unavailable.find(item => item.key === rule.key);
    const stale = p.staleRules.some(item => item.key === rule.key);
    return <SettingRow className="ccc-power-setting" key={rule.key} label={rule.label} detail={(stale || blocked) && <>
      {stale && <p className="ccc-control-caption is-warn">
        {p.profiles.some(profile => profile.name === name) ? "档案有更新，请核对并保存规则" : "档案已不可用，请重新选择"}
      </p>}
      {blocked && <p className="ccc-control-caption is-warn">档案不可用</p>}
      {blocked?.issues.map((issue, index) => <p key={index} className="ccc-control-caption">{issue}</p>)}
    </>}>
      <div className="ccc-power-setting-picker"><Select label={rule.label} size="compact" value={name} options={options}
        disabled={p.busy || !p.view?.record} onChange={value => p.setDraft({ ...p.draft, [rule.key]: value })} /></div>
    </SettingRow>;
  })}</div>;
}

function PolicyTargets({ model: p }: { model: ReturnType<typeof usePowerProfilePolicy> }) {
  return <div className="ccc-detail-stack">{POWER_RULES.map(rule => {
    const selection = p.choices[rule.key].selection;
    return <section className="ccc-review-section" key={rule.key} aria-label={rule.label}>
      <h3>{rule.label}</h3><p>{p.draft[rule.key] || "不应用档案"}</p>
      <ProfileModeAuthorization approval={selection?.modeAuthorization ?? null} />
      {selection && <DetailsDialog title={`查看「${selection.file.name}」参数`} label="查看档案参数" icon={null} wide>
        <ProfilePreview settings={selection.file.settings} modeTarget={selection.modeTarget} displayReview={selection.displayReview}
          gpuPowerReview={selection.gpuPowerReview} graphicsModeReview={selection.graphicsModeReview} />
        <ProfileModeExecutionNotes approval={selection.modeAuthorization} />
      </DetailsDialog>}
    </section>;
  })}</div>;
}

function SavedRules({ record }: { record: PowerPolicyRecord | null }) {
  return <FactList compact facts={POWER_RULES.map(rule => ({
    label: rule.label,
    icon: rule.key === "ac" ? "plug" : rule.key === "battery" ? "battery" : "sleep",
    value: record?.[rule.key]?.profile ?? "不应用档案",
  }))} />;
}
