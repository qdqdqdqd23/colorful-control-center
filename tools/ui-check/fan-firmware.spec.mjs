import { expect, test } from "@playwright/test";
import { MOCK_IPC } from "./mock-ipc.mjs";
import { openPowerArea, openWorkspace } from "./workspace.mjs";

test.beforeEach(async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
});

const fanWrites = page => page.evaluate(() => window.__uiFixture.calls.filter(({ command }) =>
  /^(save_custom_fan|set_fan|restore_fan)/.test(command)));
const editCurve = page => page.getByRole("button", { name: "编辑曲线", exact: true });
const curveDialog = page => page.getByRole("dialog", { name: "风扇曲线", exact: true });
const applyCurve = page => curveDialog(page).getByRole("button", { name: "应用", exact: true });

async function dragOffset(page, slider, from, to) {
  await expect(slider).toHaveValue(String(from));
  await slider.scrollIntoViewIfNeeded();
  const rail = await slider.locator("..").locator(".ccc-range-ticks").boundingBox();
  const y = rail.y + rail.height / 2;
  await page.mouse.move(rail.x + rail.width * from / 100, y);
  await page.mouse.down();
  await page.mouse.move(rail.x + rail.width * to / 100, y, { steps: 6 });
  await page.mouse.up();
}

test("从托盘重开后，偏移拖动绑定新档位、记忆槽和 0% 实读", async ({ page }) => {
  await page.evaluate(() => {
    const f = window.__uiFixture;
    f.fan.offsetPct = 20;
    f.fanRemembersOffset = true;
    f.fan.availableModes.push(8);
  });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  const slider = panel.getByRole("slider", { name: "加速偏移", exact: true });
  await expect(slider).toHaveValue("20");
  const visible = value => page.evaluate(value => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value });
    document.dispatchEvent(new Event("visibilitychange"));
  }, value);
  await visible("hidden");
  await page.evaluate(() => {
    const f = window.__uiFixture;
    f.performanceOptions.currentMode = 3;
    f.fan.currentMode = 8;
    f.fan.offsetPct = 0;
  });
  await visible("visible");
  await expect(slider).toHaveValue("0");
  expect(await fanWrites(page)).toEqual([]);
  await dragOffset(page, slider, 0, 30);
  await expect.poll(() => fanWrites(page)).toEqual([{ command: "set_fan_offset",
    args: { request: { expected: { mode: 8, slot: 3, offsetPct: 0 }, pct: 30 } } }]);
});

test("偏移清零后重开，拖到 30% 只保存本档偏移，不改变风扇策略", async ({ page }) => {
  const setup = state => page.evaluate(state => {
    const f = window.__uiFixture;
    f.fan.currentMode = 8;
    f.fan.availableModes.push(8);
    f.fanRemembersOffset = true;
    f.fan.offsetPct = state.offsetPct;
    f.fanSavedOffset = state.saved;
    f.fanSavedOffsets = state.slots;
  }, state);
  await setup({ offsetPct: 20, saved: 20, slots: { 2: 20, 3: 70 } });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  const slider = panel.getByRole("slider", { name: "加速偏移", exact: true });
  await dragOffset(page, slider, 20, 0);
  const state = () => page.evaluate(() => {
    const f = window.__uiFixture;
    return { offsetPct: f.fan.offsetPct, saved: f.fanSavedOffset, slots: f.fanSavedOffsets };
  });
  await expect.poll(state).toEqual({ offsetPct: 0, saved: 0, slots: { 2: 0, 3: 70 } });
  const saved = await state();
  await page.reload();
  await setup(saved);
  await openWorkspace(page, "性能与散热");
  await dragOffset(page, slider, 0, 30);
  await expect(panel.getByRole("status").filter({ hasText: "已保存风扇偏移 30%" })).toBeVisible();
  await expect(slider).toHaveValue("30");
  await expect(panel.getByRole("radio", { name: "寂静模式" })).toBeChecked();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const expected = { mode: 8, slot: 2, offsetPct: 0 };
  const command = "set_fan_offset";
  expect(await fanWrites(page)).toEqual([{ command, args: { request: { expected, pct: 30 } } }]);
  expect(await state()).toEqual({ offsetPct: 30, saved: 30, slots: { 2: 30, 3: 70 } });
});

test("自动策略回报静音时写偏移不切档，手动全速保留偏移", async ({ page }) => {
  await page.evaluate(() => {
    const f = window.__uiFixture;
    f.fan.currentMode = 2;
    f.fanReportsSilentOnAuto = true;
  });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  const slider = panel.getByRole("slider", { name: "加速偏移", exact: true });
  await dragOffset(page, slider, 0, 30);
  await expect(panel.getByRole("status", { name: "当前控制" })).toHaveText("固件当前报告静音档");
  await expect(panel.getByRole("radio", { name: "自动", exact: true })).toBeChecked();
  await expect(slider).toHaveValue("30");
  await panel.getByRole("radio", { name: "全速", exact: true }).click();
  await expect(panel.getByRole("radio", { name: "全速", exact: true })).toBeChecked();
  await expect(slider).toHaveValue("30");
  await expect(slider).toBeDisabled();
  expect((await fanWrites(page)).map(call => call.command)).toEqual(["set_fan_offset", "set_fan_mode"]);
});

test("固件实读端点支持输入和拖动，终点强度沿用固件上限", async ({ page }) => {
  await page.evaluate(() => { window.__uiFixture.fan.fans[0].t4 = 99; });
  await openWorkspace(page, "性能与散热");
  await editCurve(page).click();
  const dialog = curveDialog(page);
  const start = dialog.getByRole("spinbutton", { name: "T1 温度", exact: true });
  const end = dialog.getByRole("spinbutton", { name: "T4 温度", exact: true });
  await expect(end).toHaveValue("99");
  await expect(dialog.getByLabel("T4 固件风扇强度")).toHaveText("100%");
  await start.fill("35");
  await start.press("Enter");
  const endpoint = dialog.getByRole("slider", { name: "T4 可调点，左右调温度", exact: true });
  const plot = await dialog.locator(".ccc-plot").boundingBox();
  const handle = await endpoint.boundingBox();
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(plot.x + plot.width * 0.95, handle.y + handle.height / 2, { steps: 6 });
  await page.mouse.up();
  const requestedEnd = Number(await end.inputValue());
  expect(requestedEnd).toBeGreaterThan(90);
  expect(requestedEnd).toBeLessThan(99);
  expect(await fanWrites(page)).toEqual([]);
  await applyCurve(page).click();
  await expect.poll(() => fanWrites(page)).toMatchObject([{ command: "save_custom_fan_curves", args: {
    changes: { curves: { cpu: { t1: 35, t2: 60, d2Pct: 50, t3: 90, d3Pct: 99, t4: requestedEnd } } },
  } }]);
  await page.getByRole("radio", { name: "自定义", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.fan.fans[0])).toMatchObject({
    t1: 35, t4: requestedEnd, d4Pct: 100,
  });
  await editCurve(page).click();
  const middle = curveDialog(page).getByRole("spinbutton", { name: "T2 温度", exact: true });
  await middle.fill("61");
  await applyCurve(page).click();
  await expect.poll(async () => (await fanWrites(page)).at(-1)).toMatchObject({
    command: "save_custom_fan_curves", args: { changes: { curves: { cpu: { t1: 35, t2: 61, t4: requestedEnd } } } },
  });
});

test("选择自动后保留固件静音回读，偏移提交绑定实际档位", async ({ page }) => {
  await page.evaluate(() => {
    const data = window.__uiFixture;
    data.fan.currentMode = 8;
    if (!data.fan.availableModes.includes(8)) data.fan.availableModes.push(8);
    data.fan.offsetPct = 20;
    data.fanReportsSilentOnAuto = true;
  });
  await openWorkspace(page, "性能与散热");
  const cooling = page.getByRole("region", { name: "散热控制", exact: true });
  const offset = cooling.getByRole("slider", { name: "加速偏移", exact: true });
  const auto = cooling.getByRole("radio", { name: "自动", exact: true });
  await auto.click();
  await expect(auto).toBeChecked();
  await expect(cooling.getByRole("status", { name: "当前控制" })).toHaveText("固件当前报告静音档");
  await offset.press("ArrowRight");
  await expect.poll(() => fanWrites(page)).toEqual([
    { command: "set_fan_mode", args: { request: { mode: 0, expectedRevision: expect.any(String), customRevision: null } } },
    { command: "set_fan_offset", args: { request: { expected: { mode: 2, slot: null, offsetPct: 20 }, pct: 21 } } },
  ]);
});

test("寂静档偏移直接提交，写入失败后可按回读值重试", async ({ page }) => {
  await page.evaluate(() => {
    const data = window.__uiFixture;
    data.fan.availableModes.push(8);
    data.fan.currentMode = 8;
    data.fan.offsetPct = 20;
    data.fanWriteFault = "set_fan_offset";
  });
  await openWorkspace(page, "性能与散热");
  const cooling = page.getByRole("region", { name: "散热控制", exact: true });
  const offset = cooling.getByRole("slider", { name: "加速偏移", exact: true });
  const quiet = cooling.getByRole("radio", { name: "寂静模式", exact: true });
  await offset.press("ArrowRight");
  await expect(cooling.getByRole("alert")).toContainText("隔离风扇写入失败");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(offset).toHaveValue("20");
  await expect(quiet).toBeChecked();
  await expect(offset).toBeEnabled();
  await page.evaluate(() => { window.__uiFixture.fanWriteFault = null; });
  await offset.press("ArrowRight");
  await expect(offset).toHaveValue("21");
  await expect(cooling.getByRole("alert")).toHaveCount(0);
  await expect(quiet).toBeChecked();
  const write = { command: "set_fan_offset", args: { request: { expected: { mode: 8, slot: null, offsetPct: 20 }, pct: 21 } } };
  expect(await fanWrites(page)).toEqual([write, write]);
});

test("调整偏移忽略曲线草稿变更，当前偏移与保存槽不同时可直接补存", async ({ page }) => {
  await page.evaluate(() => {
    const f = window.__uiFixture;
    f.fan.offsetPct = 20;
    f.fanRemembersOffset = true;
    f.fanSavedOffset = 20;
    f.fanSavedOffsets = { 2: 60, 3: 70 };
  });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  const save = panel.getByRole("button", { name: "保存当前偏移", exact: true });
  await save.click();
  await expect(save).toHaveCount(0);
  expect(await page.evaluate(() => window.__uiFixture.fanSavedOffsets)).toEqual({ 2: 20, 3: 70 });
  const slider = panel.getByRole("slider", { name: "加速偏移", exact: true });
  await page.evaluate(() => { window.__uiFixture.customFanCurves = {
    kind: "twoPoint", curves: { cpu: { t2: 65, d2Pct: 40, t3: 85, d3Pct: 80 } }
  }; });
  await slider.press("ArrowRight");
  await expect(slider).toHaveValue("21");
  const expected = { mode: 0, slot: 2, offsetPct: 20 };
  await expect.poll(() => fanWrites(page)).toEqual([20, 21].map(pct => ({ command: "set_fan_offset", args: { request: { expected, pct } } })));
  expect(await page.evaluate(() => [window.__uiFixture.fan.currentMode, window.__uiFixture.fanSavedOffsets,
    window.__uiFixture.customFanCurves.curves.cpu.t2])).toEqual([0, { 2: 21, 3: 70 }, 65]);
});

test("激活自定义只应用所见草稿，拒绝提交间隙的更新及缺少来源的旧请求", async ({ page }) => {
  await page.evaluate(() => { window.__uiFixture.customFanCurves = {
    kind: "twoPoint", curves: { cpu: { t2: 65, d2Pct: 40, t3: 85, d3Pct: 80 } }
  }; });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  const custom = panel.getByRole("radio", { name: "自定义", exact: true });
  await expect(custom).toBeEnabled();
  const shown = await page.evaluate(async () => {
    const ipc = window.__TAURI_INTERNALS__;
    const { modeRevision, custom } = await ipc.invoke("read_fan_profile");
    const invoke = ipc.invoke;
    ipc.invoke = (cmd, args, ...rest) => {
      if (cmd === "set_fan_mode") window.__uiFixture.customFanCurves.curves.cpu.t2 = 70;
      return invoke(cmd, args, ...rest);
    };
    return { mode: 6, expectedRevision: modeRevision, customRevision: custom.revision };
  });
  await custom.click();
  await expect(panel.getByRole("alert")).toContainText("曲线配置已变化");
  expect(await fanWrites(page)).toEqual([{ command: "set_fan_mode", args: { request: shown } }]);
  expect(await page.evaluate(() => [window.__uiFixture.fan.currentMode, window.__uiFixture.fan.fans[0].t2])).toEqual([0, 60]);
  await expect(page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_fan_mode", { mode: 6 }))).rejects.toThrow();
  await custom.click();
  await expect(custom).toBeChecked();
  expect(await page.evaluate(() => window.__uiFixture.fan.fans[0].t2)).toBe(70);
});

test("外部预设已变化时拒绝使用过期来源切换全速", async ({ page }) => {
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  await expect(panel.getByRole("radio", { name: "自动", exact: true })).toBeChecked();
  await page.evaluate(() => { window.__uiFixture.performanceOptions.currentMode = 3; });
  await panel.getByRole("radio", { name: "全速", exact: true }).click();
  await expect(panel.getByRole("alert")).toContainText("风扇控制来源已变化");
  expect(await page.evaluate(() => window.__uiFixture.fan.currentMode)).toBe(0);
});

test("读取十级 RPM 表失败只封闭编辑和自定义，基本档位仍可切换", async ({ page }) => {
  await page.evaluate(() => {
    window.__uiFixture.fanKind = "rpmTable";
    window.__uiFixture.fan.curveReadError = "读取十级 RPM 曲线失败：隔离回读错误";
  });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  await expect(panel.getByRole("alert")).toContainText("读取十级 RPM 曲线失败");
  await expect(editCurve(page)).toBeDisabled();
  await expect(panel.getByRole("radio", { name: "自定义", exact: true })).toBeDisabled();
  const full = panel.getByRole("radio", { name: "全速", exact: true });
  await full.click();
  await expect(full).toBeChecked();
  const auto = panel.getByRole("radio", { name: "自动", exact: true });
  await auto.click();
  await expect(auto).toBeChecked();
});

test("首次读取风扇失败仍可单独保存娱乐档的性能偏好", async ({ page }) => {
  await page.evaluate(() => {
    const f = window.__uiFixture;
    f.performanceOptions.currentMode = 3;
    f.entertainmentOptions = false;
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = (cmd, args, ...rest) => cmd === "read_fan_profile"
      ? Promise.reject(new Error("隔离风扇读数不可用")) : invoke(cmd, args, ...rest);
  });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  await expect(panel.getByRole("alert")).toContainText("隔离风扇读数不可用");
  await panel.getByRole("switch", { name: "风扇加速", exact: true }).check();
  expect(await page.evaluate(() => [window.__uiFixture.fan.currentMode, window.__uiFixture.performanceOptions.current.turboFan])).toEqual([0, true]);
  expect(await fanWrites(page)).toEqual([]);
});

test("档案应用保留非整百分比，编辑温度不会舍入实际 RPM，取消不写入", async ({ page }) => {
  await page.evaluate(() => {
    const fixture = window.__uiFixture;
    fixture.fanKind = "rpmTable";
    const points = Array.from({ length: 10 }, (_, index) => {
      const rpm = index === 9 ? 5000 : 1003 + index * 400;
      return { tempC: 40 + 5 * index, rpm, downTempC: index ? 36 + 5 * index : 0, downRpm: rpm };
    });
    Object.assign(fixture.profile.settings, { fanMode: 6, fanCurves: null, fanOffsetPct: null,
      fanRpmCurves: { cpu: { maximumRpm: 5000, points } } });
  });
  await openPowerArea(page, "配置档案");
  const preview = page.getByRole("region", { name: "档案预览", exact: true });
  await preview.getByRole("button", { name: "应用档案", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__uiFixture.fan.rpmFans[0]?.points[0].rpm)).toBe(1003);
  await openWorkspace(page, "性能与散热");
  await editCurve(page).click();
  const dialog = curveDialog(page);
  await dialog.getByRole("slider", { name: "第 1 级温度与转速", exact: true }).press("ArrowRight");
  await expect(dialog.getByRole("spinbutton", { name: "RPM 温度" })).toHaveValue("41");
  await expect(dialog).toContainText("当前级 1003 RPM");
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  expect(await fanWrites(page)).toEqual([]);
  expect(await page.evaluate(() => window.__uiFixture.fan.rpmFans[0].points[0])).toEqual({
    tempC: 40, rpm: 1003, downTempC: 0, downRpm: 1003,
  });
});

test("自定义目标相同不重写，外部更新的 GPU 表不被 CPU 草稿覆盖", async ({ page }) => {
  await page.evaluate(() => {
    const f = window.__uiFixture;
    f.fanKind = "rpmTable";
    f.fan.currentMode = 6;
    const cpu = Array.from({ length: 10 }, (_, index) => {
      const rpm = index === 9 ? 5000 : 1000 + index * 400;
      return { tempC: 45 + index * 5, rpm, downTempC: index ? 41 + index * 5 : 0, downRpm: rpm };
    });
    const gpu = cpu.map(point => ({ ...point }));
    gpu[0].rpm = gpu[0].downRpm = 1250;
    f.fan.rpmFans = [{ id: "cpu", maximumRpm: 5000, points: cpu }, { id: "gpu1", maximumRpm: 5000, points: gpu }];
    f.customFanCurves = { kind: "rpmTable", curves: { cpu: { maximumRpm: 5000, points: structuredClone(cpu) } } };
  });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  const custom = panel.getByRole("radio", { name: "自定义", exact: true });
  await expect(custom).toBeChecked();
  await custom.click();
  expect(await fanWrites(page)).toEqual([]);
  await panel.getByRole("radio", { name: "自动", exact: true }).click();
  await expect(panel.getByRole("radio", { name: "自动", exact: true })).toBeChecked();
  const reads = await page.evaluate(() => {
    window.__uiFixture.fan.rpmFans[1].points[0].rpm = 1107;
    const previous = window.__uiFixture.calls.filter(call => call.command === "read_fan_profile").length;
    window.__uiEmit("hardware-controls-changed", null);
    return previous;
  });
  await expect.poll(() => page.evaluate(() => window.__uiFixture.calls.filter(call => call.command === "read_fan_profile").length))
    .toBeGreaterThan(reads);
  await custom.click();
  await expect(custom).toBeChecked();
  expect(await page.evaluate(() => window.__uiFixture.fan.rpmFans.map(fan => fan.points[0].rpm))).toEqual([1000, 1107]);
});
