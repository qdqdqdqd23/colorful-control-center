export async function invokeKeymap(data, command, args) {
  if (command === "preview_keymap_import") {
    if (data.keymapImportFault) throw new Error(data.keymapImportFault);
    const file = JSON.parse(args.json);
    if (file.version !== 1 || !file.name?.trim() || file.configuration?.devices?.length !== 2) throw new Error("映射配置格式无效");
    return structuredClone(file);
  }
  if (command === "read_keymap") {
    if (data.keymapReadFault) throw new Error(data.keymapReadFault);
    return structuredClone(data.keymap);
  }
  if (command === "start_keymap_recording") {
    if (data.keymapRecordingDelay) await new Promise(resolve => setTimeout(resolve, data.keymapRecordingDelay));
    data.keymapCapture = { active: true, steps: [], reason: null, elapsedMs: 0 };
    return structuredClone(data.keymapCapture);
  }
  if (command === "read_keymap_recording") return structuredClone(data.keymapCapture);
  if (command === "stop_keymap_recording") {
    if (data.keymapCapture) data.keymapCapture = { ...data.keymapCapture, active: false, reason: "已停止录制" };
    return structuredClone(data.keymapCapture ?? null);
  }
  const profile = data.keymap, revision = args.request?.expectedRevision;
  if (!profile || revision !== profile.revision) throw new Error("按键映射配置已变化");
  if (data.keymapCapture?.active) throw new Error("请先结束宏录制");
  if (command !== "apply_keymap") throw new Error(`未知按键映射命令：${command}`);
  if (!args.request?.configuration || args.request.configuration.devices?.length !== 2) throw new Error("映射配置须同时包含键盘与鼠标");
  if (data.keymapFault) {
    const error = data.keymapFault;
    data.keymapFault = null;
    throw new Error(error);
  }
  profile.revision = `keymap-${++data.keymapRevision}`;
  profile.configuration = structuredClone(args.request.configuration);
  profile.runtime = {
    running: profile.configuration.devices.some(group => group.enabled && group.bindings.length > 0),
    error: null,
  };
  return null;
}
