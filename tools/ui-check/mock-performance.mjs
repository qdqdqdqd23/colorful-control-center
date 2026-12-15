import { appliesPerformanceOptions, optionCommand, entertainmentCommand, modePreviewTarget, rememberMode, applyModeFan, applyModeGpu } from "./mock-mode-state.mjs";

export function applyFanTargets(data, { kind, curves }, preview = false) {
  if (kind === "twoPoint") {
    if (preview) return;
    for (const fan of data.fan.fans) if (curves[fan.id]) Object.assign(fan, curves[fan.id]);
  } else {
    const fans = fanProfile(data).rpmFans;
    if (!Object.keys(curves).length) throw new Error("没有提供 RPM 曲线");
    for (const [id, { maximumRpm, points }] of Object.entries(curves)) {
      const fan = fans.find(item => item.id === id);
      if (!fan) throw new Error(`${id} 风扇不存在`);
      if (maximumRpm !== fan.maximumRpm) throw new Error("风扇最大转速与目标不一致");
      if (points.length !== 10) throw new Error("需要十级 RPM 曲线");
      for (const [index, point] of points.entries()) {
        const previous = points[index - 1];
        if (!Number.isInteger(point.tempC) || point.tempC < 0 || point.tempC > 100 || previous && point.tempC <= previous.tempC)
          throw new Error("十级温度须在 0–100°C，升温阈值须严格递增");
        if (!Number.isInteger(point.rpm) || point.rpm > maximumRpm || point.rpm < (previous?.rpm ?? Math.round(maximumRpm / 5)))
          throw new Error("新曲线转速须在 20–100% 单调不降");
        if (point.downTempC !== (previous ? previous.tempC + 1 : 0) || point.downRpm !== point.rpm)
          throw new Error("新曲线的回降温度或转速不符合固件编辑规则");
      }
      if (points.at(-1).rpm !== maximumRpm) throw new Error("新曲线末级须为 100%");
    }
    if (!preview) data.fan.rpmFans = fans.map(fan => curves[fan.id] ? { ...fan, points: structuredClone(curves[fan.id].points) } : fan);
  }
}

export function fanProfile(data) {
  const powerMode = data.performanceOptions.currentMode;
  const fan = data.fan;
  const currentMode = fan.currentMode;
  const selectedMode = currentMode === 2 && data.fanReportsSilentOnAuto ? 0 : currentMode;
  const turbo = powerMode === 2 && data.performanceOptions.current.turboFan === true ||
    powerMode === 3 && !!(entertainmentCommand(data) & 64);
  const customBlockedReason = fan.curveReadError ?? (turbo ? "风扇加速不能与自定义固件风扇曲线同时启用" : null);
  const offsetSlot = data.fanRemembersOffset && [0, 1, 2, 3].includes(powerMode) ? powerMode : null;
  const slotError = data.fanRemembersOffset && offsetSlot === null ? "当前电源模式不能映射到风扇记忆槽" : null;
  const offsetBlockedReason = fan.offsetBlockedReason ?? fan.blockedReason ?? slotError ??
    ([0, 8].includes(selectedMode) && fan.availableModes.includes(selectedMode) ? null : "仅自动或寂静模式可调节加速偏移。");
  const savedSlot = data.fanSavedOffsets?.[offsetSlot];
  const offsetNeedsSave = fan.offsetPct != null && (data.fanSavedOffset != null && fan.offsetPct !== data.fanSavedOffset ||
    offsetSlot !== null && savedSlot != null && savedSlot !== fan.offsetPct);
  const profile = { ...fan, currentMode, selectedMode, customBlockedReason, offsetSlot, offsetBlockedReason, offsetNeedsSave };
  if (data.fanKind !== "rpmTable") return profile;
  return { ...profile, curveKind: "rpmTable", offsetPct: null, offsetNeedsSave: false, offsetBlockedReason: "此机型不支持风扇加速偏移。", fans: [],
    rpmFans: fan.curveReadError ? [] : fan.rpmFans.length ? fan.rpmFans : [{ id: "cpu", maximumRpm: 5000,
      points: Array.from({ length: 10 }, (_, index) => {
        const rpm = index === 9 ? 5000 : 1000 + index * 400;
        return { tempC: 40 + index * 5, rpm, downTempC: index ? 36 + index * 5 : 0, downRpm: rpm };
      }) }] };
}

export function fanView(data) {
  const profile = fanProfile(data);
  const preset = data.performanceOptions.currentMode;
  const modeRevision = JSON.stringify([profile.currentMode, profile.selectedMode, preset]);
  const saved = data.customFanCurves ?? null;
  const channels = profile.curveKind === "twoPoint" ? profile.fans : profile.rpmFans;
  const pending = !!saved && (saved.kind !== profile.curveKind || Object.entries(saved.curves).some(([id, points]) => {
    const live = channels.find(fan => fan.id === id && fan.present !== false);
    return !live || Object.keys(points).some(key => JSON.stringify(live[key]) !== JSON.stringify(points[key]));
  }));
  const revision = JSON.stringify([profile.curveKind, channels, saved, profile.curveKind === "rpmTable" ? preset : null]);
  return { ...profile, modeRevision, modeError: null, custom: profile.customSupported && !profile.curveReadError ? { revision, saved, pending } : null, customError: null };
}

export function applyPerformanceOptions(data, { values, quietFan, replaceCustomFan }, quiet) {
  const p = data.performanceOptions;
  const performance = p.currentMode === 2;
  const active = appliesPerformanceOptions(data, p.currentMode);
  if (!performance && p.currentMode !== 3) return { ok: false, message: "请在性能模式或娱乐模式配置性能选项" };
  if (quietFan !== null && !quiet) return { ok: false, message: "当前模式或固件未开放寂静模式" };
  if (quietFan !== null && quietFan !== "current" && (performance || !["entertainmentOn", "entertainmentOff"].includes(quietFan)))
    return { ok: false, message: "娱乐档寂静目标无效" };
  const beforeCommand = performance ? optionCommand(2, p.current.turboFan, p.current.dtt) : entertainmentCommand(data);
  const turbo = !!(beforeCommand & 64);
  const next = { turboFan: values.turboFan ?? p.current.turboFan, dtt: values.dtt ?? p.current.dtt };
  const nextTurbo = active && (values.turboFan ?? turbo);
  const nextDtt = active && (values.dtt ?? !!(beforeCommand & 128));
  const command = optionCommand(p.currentMode, nextTurbo, nextDtt);
  const quietEnabled = quietFan !== null && quietFan !== "entertainmentOff";
  if (quietEnabled && nextTurbo) return { ok: false, message: "风扇加速与寂静模式不能同时开启" };
  const preferenceChanged = quietFan !== null && quietFan !== "current" && quiet.enabled !== quietEnabled;
  const fanChanged = preferenceChanged || quietEnabled && !quiet.active || nextTurbo !== turbo;
  const custom = data.fan.currentMode === 6;
  if (replaceCustomFan) {
    const turboHandoff = !performance && !turbo && nextTurbo && !quietEnabled;
    const expectedTurbo = turboHandoff ? true : turbo && quietEnabled ? false : p.current.turboFan;
    if (!custom || !fanChanged || !turboHandoff && quietFan === null || next.turboFan !== expectedTurbo || next.dtt !== p.current.dtt)
      return { ok: false, message: "自定义风扇切换目标已变化，请重新确认" };
  }
  if (fanChanged && custom && !replaceCustomFan) return { ok: false, message: "请先确认切换风扇曲线" };
  const flagsChanged = next.turboFan !== p.current.turboFan || next.dtt !== p.current.dtt;
  const sendsCommand = active && (flagsChanged || command !== beforeCommand);
  if (sendsCommand && nextDtt && p.dttDriverAvailable !== true) return { ok: false, message: "未确认动态调校驱动，不能启用动态调校" };
  rememberMode(data, false);
  p.current = next;
  if (sendsCommand) data.modeOptionsCommand = command;
  if (fanChanged && performance) {
    data.fan.currentMode = quietEnabled ? 8 : 0;
    if (data.performanceFanMode !== null) data.performanceFanMode = data.fan.currentMode;
  }
  if (fanChanged && !performance) {
    const fields = data.modeInitial.fan.fields;
    if (quietFan === "entertainmentOn" || quietFan === "entertainmentOff") {
      if (!fields.some(field => field.offset === 9)) fields.push({ offset: 9, data: [Number(data.entertainmentQuiet)] });
      data.entertainmentQuiet = quietEnabled;
    }
    data.fan.currentMode = quietEnabled ? 8 : 0;
  }
  p.revision = `options-${++data.performanceRevision}`;
  return { ok: true, message: "已接受" };
}

export async function invokePerformance(data, command, args) {
  const p = data.performanceOptions;
  const performance = p.currentMode === 2;
  const entertainment = p.currentMode === 3;
  const appliesInCurrentMode = appliesPerformanceOptions(data, p.currentMode);
  const commandState = performance ? optionCommand(2, p.current.turboFan, p.current.dtt) : entertainmentCommand(data);
  const quiet = (performance || entertainment) && data.fan.availableModes.includes(8) ? {
    enabled: entertainment ? data.entertainmentQuiet : (data.performanceFanMode ?? data.fan.currentMode) === 8,
    active: data.fan.currentMode === 8 && !(commandState & 64),
    remembered: entertainment || data.performanceFanMode !== null,
  } : null;
  const energy = () => {
    if (data.modeEnergy.hardwarePState !== (data.modeEnergy.energyStar === null) || !data.modeEnergy.hardwarePState && ![0, 1, 2].includes(data.modeEnergy.energyStar)) throw new Error("固件节能状态不可恢复");
    return structuredClone(data.modeEnergy);
  };
  const unsupported = [20720, 20724].includes(data.unsupportedModeProduct);
  const blockedReason = unsupported ? `尚未支持${data.unsupportedModeProduct}机型的完整电源模式控制` : data.calibration.workerRunning || data.calibration.recoveryRequired
    ? "电池校准正在接管或尚需恢复，暂不能切换电源模式及其关联策略" : null;
  const availableModes = unsupported ? [] : [0, 1, 2, 3];
  const modeBlocked = !unsupported && ![0, 1, 2, 3].includes(p.currentMode)
    ? "当前原厂模式未知，无法确认恢复前态" : blockedReason;
  switch (command) {
    case "read_oem_power_mode": {
      return { currentMode: p.currentMode, acMode: data.acMode, energy: unsupported ? null : energy(), availableModes,
        blockedReason: modeBlocked, targets: availableModes.map(mode => modePreviewTarget(data, mode)) };
    }
    case "read_oem_performance_options":
      if (data.performanceReadFault) throw new Error(data.performanceReadFault);
      return structuredClone({ ...p, appliesInCurrentMode,
        turboActive: !!(commandState & 64), dttActive: !!(commandState & 128),
        quietFan: quiet, blockedReason });
    case "apply_oem_performance_options":
      if (blockedReason) return { ok: false, message: blockedReason };
      if (args.request.expectedRevision !== p.revision) return { ok: false, message: "性能选项预览已变化" };
      if (data.performanceFault) return { ok: false, message: data.performanceFault };
      return applyPerformanceOptions(data, args.request, quiet);
    case "apply_oem_power_mode":
      if (modeBlocked) return { ok: false, message: modeBlocked };
      if (!availableModes.includes(args.expected.mode)) return { ok: false, message: "固件未声明支持此电源模式" };
      if (args.expected.acMode !== args.expected.mode) return { ok: false, message: "插电偏好目标未预览" };
      if (JSON.stringify(args.expected.energy) !== JSON.stringify((await invokePerformance(data, "read_oem_power_mode", {})).targets.find(target => target.mode === args.expected.mode)?.energy)) return { ok: false, message: "固件节能目标已变化" };
      if (JSON.stringify(args.expected) !== JSON.stringify(modePreviewTarget(data, args.expected.mode))) return { ok: false, message: "模式联动条件已变化，请重新读取后再切换" };
      if (args.expected.unavailableReason) return { ok: false, message: args.expected.unavailableReason };
      if (args.confirmedFnKey && args.confirmedFnKey.modeRevision !== args.expected.revision)
        return { ok: false, message: "确认的模式目标已变化，请重新选择" };
      if (data.fnKey) {
        const confirmation = { identity: data.fnKey, modeRevision: args.expected.revision };
        if (!args.confirmedFnKey) return { confirmFnKey: structuredClone(confirmation) };
        if (JSON.stringify(args.confirmedFnKey.identity) !== JSON.stringify(data.fnKey))
          return { ok: false, message: "原厂 FnKey 已重新启动，请重新选择模式并确认" };
        if (data.fnKeyExitFault) return { ok: false, message: data.fnKeyExitFault };
        data.fnKey = null;
      }
      if (data.modeApplyFault) return { ok: false, message: data.modeApplyFault };
      if (args.expected.gpu?.status !== "ready") return { ok: false, message: "模式GPU预览不可执行" };
      if (args.expected.gpu.value.clocks.candidate.decision?.target && !args.expected.gpu.value.clocks.candidate.projected) return { ok: false, message: "隔离夹具未注入确认后的GPU读数" };
      rememberMode(data, true, args.expected); applyModeGpu(data, args.expected);
      data.acMode = args.expected.acMode; p.currentMode = args.expected.mode;
      data.modeOptionsCommand = optionCommand(p.currentMode, args.expected.turbo, args.expected.dtt);
      data.modeEnergy = structuredClone(args.expected.energy);
      applyModeFan(data, args.expected);
      p.revision = `options-${++data.performanceRevision}`; return { ok: true, message: "模式已应用" };
  }
  throw new Error(`未声明的原厂模式命令：${command}`);
}
