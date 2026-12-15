import { test, expect } from "@playwright/test";
import { MOCK_IPC } from "./mock-ipc.mjs";
import { expectSeriesGradient } from "./series-gradient.mjs";
import { openWorkspace, openPowerArea } from "./workspace.mjs";

test.beforeEach(async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
});

async function expectPlotScale(frame, temperatures, measure) {
  await expect(frame.locator(".ccc-plot-measure")).toHaveText(measure);
  await expect(frame.locator(".ccc-plot-unit")).toHaveText("温度 °C");
  await expect(frame.locator(".ccc-plot-axis > span")).toHaveText(temperatures.map(String));
  await expect(frame.locator(".ccc-plot-ylabels > span")).toHaveText(["100%", "80%", "60%", "40%", "20%", "0%"]);
  const alignment = await frame.evaluate(element => {
    const x = [...element.querySelectorAll(".ccc-plot-axis > span")].map(label => label.getBoundingClientRect());
    const y = [...element.querySelectorAll(".ccc-plot-ylabels > span")].map(label => label.getBoundingClientRect());
    const [left, right] = [...element.querySelectorAll(".ccc-plot-units > span")].map(label => label.getBoundingClientRect());
    const lines = [...element.querySelectorAll(".ccc-plot-grid line")];
    const offsets = lines.map((line, index) => {
      const point = new DOMPoint(Number(line.getAttribute("x1")), Number(line.getAttribute("y1"))).matrixTransform(line.getScreenCTM());
      if (index < x.length) return Math.abs(x[index].left + x[index].width / 2 - point.x);
      const label = y[index - x.length];
      return Math.abs(label.top + label.height / 2 - point.y);
    });
    return {
      offsets,
      tickOverlap: x.slice(1).some((label, index) => label.left < x[index].right),
      titlesAtBottom: left.top === right.top && x.every(tick => tick.bottom <= left.top),
    };
  });
  expect(alignment.offsets).toHaveLength(temperatures.length + 6);
  expect(Math.max(...alignment.offsets)).toBeLessThan(1);
  expect(alignment.tickOverlap).toBe(false);
  expect(alignment.titlesAtBottom).toBe(true);
}

async function startDrag(page, frame, handle, temperature, percentage) {
  await frame.scrollIntoViewIfNeeded();
  await handle.scrollIntoViewIfNeeded();
  const origin = await handle.boundingBox();
  await page.mouse.move(origin.x + origin.width / 2, origin.y + origin.height / 2);
  await page.mouse.down();
  await moveCurvePoint(page, frame, temperature, percentage);
}

async function moveCurvePoint(page, frame, temperature, percentage) {
  const target = await frame.locator(".ccc-plot").evaluate((plot, { temperature, percentage }) => {
    const bounds = plot.getBoundingClientRect();
    const domain = plot.querySelector("svg").viewBox.baseVal;
    return { x: bounds.left + (temperature - domain.x) / domain.width * bounds.width,
      y: bounds.top + (1 - percentage / 100) * bounds.height };
  }, { temperature, percentage });
  await page.mouse.move(target.x, target.y);
}

async function expectNoFanWrites(page) {
  const { calls, faults } = await page.evaluate(() => window.__uiFixture);
  expect(calls.filter(({ command }) => /^(apply_|set_fan|restore_fan|save_custom_fan)/.test(command))).toEqual([]);
  expect(faults).toEqual([]);
}

const fanWrites = (page) => page.evaluate(() => window.__uiFixture.calls.filter(({ command }) =>
  /^(save_custom_fan|set_fan|restore_fan)/.test(command)));
const editCurve = page => page.getByRole("button", { name: "编辑曲线", exact: true });
const curveDialog = page => page.getByRole("dialog", { name: "风扇曲线", exact: true });
const applyCurve = page => curveDialog(page).getByRole("button", { name: "应用", exact: true });

async function expectWideEditorLayout(dialog, frame, fields) {
  const [modal, plot, points] = await Promise.all([
    dialog.boundingBox(), frame.boundingBox(), fields.boundingBox(),
  ]);
  expect(plot.x).toBeGreaterThan(modal.x);
  const card = fields.locator(".ccc-fan-field-group").first();
  await expect(frame).toHaveCSS("background-color", await card.evaluate(node => getComputedStyle(node).backgroundColor));
  await expect(frame).toHaveCSS("border-radius", await card.evaluate(node => getComputedStyle(node).borderRadius));
  expect(points.x).toBeGreaterThan(plot.x + plot.width);
  expect(points.x + points.width).toBeLessThan(modal.x + modal.width);
  expect(points.y).toBeCloseTo(plot.y, 0);
  expect(points.y + points.height).toBeCloseTo(plot.y + plot.height, 0);
}

test("自定义档默认显示表盘，保存点位后再次点选自定义才写入", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1050 });
  await page.evaluate(() => {
    const { fan } = window.__uiFixture;
    fan.currentMode = 6;
    fan.availableModes.push(8);
    fan.offsetPct = 30;
    Object.assign(fan.fans[0], { t1: 51, d1Pct: 23, t2: 60, d2Pct: 32, t3: 80, d3Pct: 33 });
    fan.fans.push({ ...fan.fans[0], id: "gpu1", t1: 15 });
  });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  const live = page.getByRole("region", { name: "风扇实况", exact: true });
  const gauges = live.locator(".ccc-fan-speed-grid");
  const dialog = curveDialog(page);
  const frame = dialog.locator(".ccc-plot-frame");
  const custom = panel.getByRole("radio", { name: "自定义", exact: true });
  await expect(live.getByRole("heading", { name: "风扇转速" })).toBeVisible();
  await expect(custom).toBeChecked();
  await expect(dialog).toBeHidden();
  await expect(editCurve(page)).toHaveAttribute("aria-haspopup", "dialog");
  await panel.screenshot({ path: "target/ui-check/cooling-custom-gauges.png" });
  await editCurve(page).click();
  await expect(dialog.getByRole("heading", { name: "风扇曲线", exact: true })).toBeFocused();
  await expect(gauges).toBeVisible();
  await expect(applyCurve(page)).toBeDisabled();
  await expectPlotScale(frame, [0, 20, 40, 60, 80, 100], "风扇强度");
  await expect(frame.getByRole("group", { name: "温度与风扇强度曲线", exact: true })).toBeVisible();
  await expect(frame.locator(".ccc-plot-current")).toHaveCount(0);
  const cpuCurve = frame.getByRole("group", { name: "CPU 风扇曲线" });
  const gpuCurve = frame.getByRole("group", { name: "GPU 1 风扇曲线" });
  await expectSeriesGradient(cpuCurve.locator(".ccc-plot-draft"), "stroke", "curve-cpu");
  await expectSeriesGradient(gpuCurve.locator(".ccc-plot-draft"), "stroke", "curve-gpu1");
  await expect(gpuCurve.locator(".ccc-plot-draft")).toHaveAttribute("d", /^M15,/);
  const fields = dialog.locator(".ccc-fan-fields");
  await expect(fields.getByText("风扇强度 %", { exact: true })).toHaveCount(2);
  await expect(dialog.getByRole("group", { name: / 实况$/ })).toHaveCount(0);
  await expect(dialog.getByRole("tablist")).toHaveCount(0);
  await expectWideEditorLayout(dialog, frame, fields);
  const handle = cpuCurve.getByRole("slider", { name: /^T3\/D3 可调点/ });
  const duty = fields.getByRole("group", { name: "CPU 曲线点" }).getByRole("spinbutton", { name: "T3 风扇强度" });
  const gpuDuty = fields.getByRole("group", { name: "GPU 1 曲线点" }).getByRole("spinbutton", { name: "T3 风扇强度" });
  await duty.focus();
  await expect(cpuCurve).toHaveAttribute("data-front", "true");
  await startDrag(page, frame, handle, 80, 60);
  await expect(duty).toHaveValue("60");
  await expect(fields.locator(".ccc-curve-point[data-selected=true]")).toContainText("T3");
  await expect(frame.locator(".ccc-plot-current")).toHaveCount(1);
  expect(await page.evaluate(() => window.__uiFixture.fan.currentMode)).toBe(6);
  await expectNoFanWrites(page);
  await page.mouse.up();
  await expect(duty).toHaveValue("60");
  await expect(frame.locator(".ccc-plot-current")).toHaveCount(1);
  await expectNoFanWrites(page);
  await handle.focus();
  await page.keyboard.down("ArrowUp");
  await page.keyboard.down("ArrowUp");
  await expect(duty).toHaveValue("62");
  await page.keyboard.up("ArrowUp");
  await expect(duty).toHaveValue("62");
  await startDrag(page, frame, handle, 85, 75);
  await expect(duty).toHaveValue("75");
  await handle.dispatchEvent("pointercancel", { pointerId: 1, pointerType: "mouse", isPrimary: true, bubbles: true });
  await page.mouse.up();
  await expect(duty).toHaveValue("62");
  await page.evaluate(async () => window.__uiEmitHardware(window.__uiHardwareSnapshot()));
  await expect(gauges.locator(".ccc-fan-dial").first()).toHaveAttribute("aria-valuetext", "1800 RPM");
  await expect(gpuDuty).toHaveValue("33");
  await gpuDuty.fill("42");
  await expect(gpuCurve).toHaveAttribute("data-front", "true");
  await gpuDuty.press("Enter");
  await gpuDuty.blur();
  await expectNoFanWrites(page);
  await dialog.screenshot({ path: "target/ui-check/cooling-custom-editor.png" });
  await applyCurve(page).click();
  await expect(dialog).toBeHidden();
  await expect(live.getByRole("heading", { name: "风扇转速" })).toBeVisible();
  expect(await fanWrites(page)).toEqual([{ command: "save_custom_fan_curves", args: {
    expectedRevision: expect.any(String), changes: { kind: "twoPoint", curves: {
      cpu: { t2: 60, d2Pct: 32, t3: 80, d3Pct: 62 }, gpu1: { t2: 60, d2Pct: 32, t3: 80, d3Pct: 42 },
    } },
  } }]);
  const actualDuty = () => page.evaluate(() => window.__uiFixture.fan.fans.map(fan => fan.d3Pct));
  expect(await actualDuty()).toEqual([33, 33]);
  await custom.click();
  await expect.poll(actualDuty).toEqual([62, 42]);
});

test("曲线拖动分别吸附整十温度和风扇强度，移远后释放", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 820 });
  await page.evaluate(() => { window.__uiFixture.fan.currentMode = 6; });
  await openWorkspace(page, "性能与散热");
  await editCurve(page).click();
  const frame = page.locator(".ccc-plot-frame:visible");
  const handle = frame.getByRole("slider", { name: /^T2\/D2 可调点/ });
  const temperature = page.getByRole("spinbutton", { name: "T2 温度", exact: true });
  const duty = page.getByRole("spinbutton", { name: "T2 风扇强度", exact: true });
  await startDrag(page, frame, handle, 71, 61);
  await expect(temperature).toHaveValue("70");
  await expect(duty).toHaveValue("60");
  await moveCurvePoint(page, frame, 71.25, 62);
  await expect(temperature).toHaveValue("70");
  await expect(duty).toHaveValue("60");
  await moveCurvePoint(page, frame, 74, 64);
  await expect(temperature).toHaveValue("74");
  await expect(duty).toHaveValue("64");
  await moveCurvePoint(page, frame, 69, 65);
  await expect(temperature).toHaveValue("70");
  await expect(duty).toHaveValue("65");
  await expectNoFanWrites(page);
  await page.mouse.up();
  await expectNoFanWrites(page);
  await applyCurve(page).click();
  await expect.poll(() => fanWrites(page)).toMatchObject([
    { command: "save_custom_fan_curves", args: { changes: { curves: { cpu: { t2: 70, d2Pct: 65 } } } } },
  ]);
});
test("回车和失焦只暂存点位，取消丢弃草稿，应用含当前输入", async ({ page }) => {
  await page.evaluate(() => { window.__uiFixture.fan.currentMode = 6; });
  await openWorkspace(page, "性能与散热");
  await editCurve(page).click();
  const dialog = curveDialog(page);
  const input = dialog.getByRole("spinbutton", { name: "T2 风扇强度" });
  await input.fill("62");
  await expect(page.locator('.ccc-plot-handle[data-point="p2"]:visible')).toHaveClass(/is-selected/);
  await expect(page.locator(".ccc-plot-draft:visible")).toHaveAttribute("d", /L60,38/);
  await input.press("Escape");
  await input.blur();
  await expect(input).toHaveValue("50");
  await expectNoFanWrites(page);
  await input.fill("62");
  await input.press("Enter");
  await expect(input).toHaveValue("62");
  await expect(input).toBeEnabled();
  await input.fill("");
  await input.blur();
  await expect(input).toHaveValue("62");
  await input.fill("70");
  await input.blur();
  await expect(input).toHaveValue("70");
  await expectNoFanWrites(page);
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(editCurve(page)).toBeFocused();
  await editCurve(page).click();
  await expect(input).toHaveValue("50");
  await input.fill("62");
  await applyCurve(page).click();
  await expect.poll(() => fanWrites(page)).toMatchObject([{ command: "save_custom_fan_curves", args: {
    changes: { curves: { cpu: { t2: 60, d2Pct: 62, t3: 90, d3Pct: 99 } } },
  } }]);
});

test("风扇曲线弹窗限制背景焦点，关闭或 Escape 丢弃草稿", async ({ page }) => {
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  await expect(panel.getByRole("button", { name: "恢复设置", exact: true })).toHaveCount(0);
  const trigger = editCurve(page);
  const triggerNode = await trigger.elementHandle();
  const dialog = curveDialog(page);
  const heading = dialog.getByRole("heading", { name: "风扇曲线", exact: true });
  const close = dialog.getByRole("button", { name: "关闭弹窗", exact: true });
  const input = dialog.getByRole("spinbutton", { name: "T2 风扇强度" });
  for (const dismiss of [() => close.click(), () => heading.press("Escape")]) {
    await trigger.click();
    await expect(heading).toBeFocused();
    expect(await dialog.evaluate(node => node.matches(":modal"))).toBe(true);
    await triggerNode.evaluate(node => node.focus());
    await expect(heading).toBeFocused();
    await expect(input).toHaveValue("50");
    await input.fill("62");
    await input.press("Enter");
    await expect(applyCurve(page)).toBeEnabled();
    await dismiss();
    await expect(dialog).toBeHidden();
    await expect(trigger).toBeFocused();
  }
  await trigger.click();
  await expect(input).toHaveValue("50");
  await expectNoFanWrites(page);
});

test("偏移滑杆拖动和方向键连按只在释放后写入一次", async ({ page }) => {
  await openWorkspace(page, "性能与散热");
  const slider = page.getByRole("slider", { name: "加速偏移", exact: true });
  await slider.scrollIntoViewIfNeeded();
  const box = await slider.boundingBox();
  const y = box.y + box.height / 2;
  await page.mouse.move(box.x + box.width * 0.2, y);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width * 0.6, y, { steps: 6 });
  const target = Number(await slider.inputValue());
  expect(target).toBeGreaterThan(45);
  expect(target).toBeLessThan(75);
  await expectNoFanWrites(page);
  await page.mouse.up();
  await expect.poll(() => fanWrites(page)).toEqual([{ command: "set_fan_offset",
    args: { request: { expected: { mode: 0, slot: null, offsetPct: 0 }, pct: target } } }]);
  await expect(slider).toHaveValue(String(target));
  await expect(slider).toBeEnabled();

  await slider.focus();
  await page.keyboard.down("ArrowRight");
  await page.keyboard.down("ArrowRight");
  await expect(slider).toHaveValue(String(target + 2));
  expect(await fanWrites(page)).toHaveLength(1);
  await page.keyboard.up("ArrowRight");
  await expect.poll(() => fanWrites(page)).toHaveLength(2);
  expect((await fanWrites(page)).at(-1)).toEqual({ command: "set_fan_offset",
    args: { request: { expected: { mode: 0, slot: null, offsetPct: target }, pct: target + 2 } } });
  await expect(slider).toHaveValue(String(target + 2));
});

test("寂静档在松开方向键时提交偏移，滑杆沿用档位与能力门控", async ({ page }) => {
  await page.evaluate(() => {
    const { fan } = window.__uiFixture;
    fan.availableModes.push(5, 8);
    fan.offsetPct = 50;
  });
  await openWorkspace(page, "性能与散热");
  const fan = page.getByRole("region", { name: "散热控制", exact: true });
  const slider = fan.getByRole("slider", { name: "加速偏移", exact: true });
  const quiet = fan.getByRole("radio", { name: "寂静模式", exact: true });
  const modeOnly = "仅自动或寂静模式可调节加速偏移。";
  await expect(slider).toBeEnabled();
  await quiet.click();
  await expect(quiet).toBeChecked();
  await expect(slider).toBeEnabled();
  await expect(fan).not.toContainText(modeOnly);
  await expect(slider).toHaveValue("50");

  const quietWrite = { command: "set_fan_mode", args: { request: { mode: 8, expectedRevision: expect.any(String), customRevision: null } } };
  await slider.focus();
  await page.keyboard.down("ArrowRight");
  await expect(slider).toHaveValue("51");
  expect(await fanWrites(page)).toEqual([quietWrite]);
  await page.keyboard.up("ArrowRight");
  const writes = [quietWrite, { command: "set_fan_offset",
    args: { request: { expected: { mode: 8, slot: null, offsetPct: 50 }, pct: 51 } } }];
  await expect.poll(() => fanWrites(page)).toEqual(writes);
  await expect(slider).toBeEnabled();
  await expect(slider).toHaveValue("51");
  await expect(quiet).toBeChecked();

  for (const name of ["全速", "能效优先", "自定义"]) {
    const mode = fan.getByRole("radio", { name, exact: true });
    await mode.click();
    await expect(mode).toBeChecked();
    await expect(slider).toBeDisabled();
    await expect(fan).toContainText(modeOnly);
  }
  await fan.getByRole("radio", { name: "自动", exact: true }).click();
  await expect(slider).toBeEnabled();
  await expect(fan).not.toContainText(modeOnly);
  await page.evaluate(() => {
    window.__uiFixture.fan.offsetBlockedReason = "此机型不支持风扇加速偏移。";
    window.__uiEmit("hardware-controls-changed", null);
  });
  await expect(slider).toBeDisabled();
  await expect(fan).toContainText("此机型不支持风扇加速偏移");
  await quiet.click();
  await expect(quiet).toBeChecked();
  await expect(slider).toBeDisabled();
  expect((await fanWrites(page)).filter(({ command }) => command === "set_fan_offset")).toEqual([writes[1]]);
});

test("娱乐档寂静覆盖显示有效档位，保存偏移时绑定娱乐记忆槽", async ({ page }) => {
  await page.evaluate(() => {
    const data = window.__uiFixture;
    data.fan.availableModes.push(8);
    data.fan.offsetPct = 20;
    data.fanRemembersOffset = true;
    data.performanceOptions.currentMode = 3;
    data.entertainmentQuiet = true;
    data.fan.currentMode = 8;
  });
  await openWorkspace(page, "性能与散热");
  const fan = page.getByRole("region", { name: "散热控制", exact: true });
  await expect(fan.getByRole("radio", { name: "寂静模式", exact: true })).toBeChecked();
  const slider = fan.getByRole("slider", { name: "加速偏移", exact: true });
  await expect(slider).toBeEnabled();
  await slider.press("ArrowRight");
  await expect.poll(() => fanWrites(page)).toEqual([
    { command: "set_fan_offset", args: { request: { expected: { mode: 8, slot: 3, offsetPct: 20 }, pct: 21 } } },
  ]);
  await expect(slider).toHaveValue("21");
  await expect(fan.getByRole("radio", { name: "寂静模式", exact: true })).toBeChecked();
  expect(await page.evaluate(() => window.__uiFixture.fan.currentMode)).toBe(8);
});

test("偏移提交遇到电源档切换时回读原值，重新调整使用新记忆槽", async ({ page }) => {
  await page.evaluate(() => {
    const data = window.__uiFixture;
    data.fan.offsetPct = 20;
    data.fanRemembersOffset = true;
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke;
    ipc.invoke = (command, args, ...rest) => {
      if (command === "set_fan_offset") data.performanceOptions.currentMode = 3;
      return invoke(command, args, ...rest);
    };
  });
  await openWorkspace(page, "性能与散热");
  const fan = page.getByRole("region", { name: "散热控制", exact: true });
  const slider = fan.getByRole("slider", { name: "加速偏移", exact: true });
  await expect(slider).toBeEnabled();
  await slider.press("ArrowRight");
  await expect(fan.getByRole("alert")).toContainText("风扇偏移记忆槽已变化");
  await expect(slider).toHaveValue("20");
  await expect(slider).toBeEnabled();
  await slider.press("ArrowRight");
  await expect.poll(() => fanWrites(page)).toEqual([
    { command: "set_fan_offset", args: { request: { expected: { mode: 0, slot: 2, offsetPct: 20 }, pct: 21 } } },
    { command: "set_fan_offset", args: { request: { expected: { mode: 0, slot: 3, offsetPct: 20 }, pct: 21 } } },
  ]);
  await expect(slider).toHaveValue("21");
  await expect(fan.getByRole("alert")).toHaveCount(0);
});

test("RPM 自定义点选直接使用原表并保留停转级", async ({ page }) => {
  await page.evaluate(() => {
    const fixture = window.__uiFixture;
    fixture.fanKind = "rpmTable";
    fixture.fan.rpmFans = [{ id: "cpu", maximumRpm: 5000,
      points: Array.from({ length: 10 }, (_, index) => {
        const rpm = index === 9 ? 5000 : index * 500;
        return { tempC: 40 + index * 5, rpm, downTempC: index ? 36 + index * 5 : 0, downRpm: rpm };
      }) }];
  });
  await openWorkspace(page, "性能与散热");
  const first = page.getByRole("spinbutton", { name: "RPM 转速" });
  await expect(first).toHaveCount(0);
  await page.getByRole("radio", { name: "自定义", exact: true }).click();
  await expect(page.getByRole("radio", { name: "自定义", exact: true })).toBeChecked();
  await expect(page.getByRole("heading", { name: "风扇转速" })).toBeVisible();
  await expect(first).toHaveCount(0);
  await editCurve(page).click();
  await expect(first).toHaveValue("0");
  await expect(page.getByRole("heading", { name: "待应用变更", exact: true })).toHaveCount(0);
  expect((await fanWrites(page)).map(item => item.command)).toEqual(["set_fan_mode"]);
});
test("原厂 RPM 档案可预览停转和独立回降值，不能作为新目标写入", async ({ page }) => {
  await page.evaluate(() => {
    const fixture = window.__uiFixture;
    fixture.fanKind = "rpmTable";
    const { settings } = fixture.profile;
    settings.fanMode = 6;
    settings.fanCurves = null;
    settings.fanOffsetPct = null;
    settings.fanRpmCurves = { cpu: { maximumRpm: 5000, points: Array.from({ length: 10 }, (_, index) => ({
      tempC: 40 + 5 * index, rpm: index ? 501 * index : 0, downTempC: index ? 32 + 5 * index : 0, downRpm: 403 * index,
    })) } };
  });
  await openPowerArea(page, "配置档案");
  await expect(page.getByRole("img", { name: "CPU 当前与档案曲线" })).toBeVisible();
  const preview = page.getByRole("region", { name: "档案预览", exact: true });
  await expect(preview).toContainText("新曲线转速须在 20–100% 单调不降");
  await expect(preview.getByRole("button", { name: "应用档案", exact: true })).toHaveCount(0);
  await expectNoFanWrites(page);
});

test("窄窗深色下单一风扇设置展示十级 RPM 图及固定转速端点", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 720 });
  await page.evaluate(() => {
    document.documentElement.dataset.theme = "dark";
    window.__uiFixture.fanKind = "rpmTable";
    window.__uiFixture.fan.currentMode = 6;
  });
  await openWorkspace(page, "性能与散热");
  const custom = page.getByRole("radio", { name: "自定义", exact: true });
  await expect(custom).toBeChecked();
  await editCurve(page).click();
  const dialog = curveDialog(page);
  const frame = dialog.locator(".ccc-plot-frame");
  const fields = dialog.locator(".ccc-fan-fields");
  await expectPlotScale(frame, [0, 20, 40, 60, 80, 100], "目标转速");
  const [modalBox, plotBox, pointBox] = await Promise.all([
    dialog.boundingBox(), frame.boundingBox(), fields.boundingBox(),
  ]);
  expect(modalBox.x).toBeGreaterThan(0);
  expect(modalBox.x + modalBox.width).toBeLessThan(360);
  expect(plotBox.y + plotBox.height).toBeLessThan(pointBox.y);
  await expect(frame.locator(".ccc-plot-draft")).toHaveAttribute("d", /^M0,80 H40 H45 V72.*H100$/);
  await expect(frame.locator(".ccc-plot-area")).toHaveAttribute("d", /^M0,80 .*H100 L100,100 H0 Z$/);
  await expect(fields).toContainText("最大转速 5000 RPM");
  await dialog.screenshot({ path: "target/ui-check/fan-grid-rpm-dark-360.png" });
  const rpmPoint = frame.getByRole("slider", { name: "第 1 级温度与转速", exact: true });
  await startDrag(page, frame, rpmPoint, 21, 21);
  await expect(rpmPoint).toHaveAttribute("aria-valuetext", "20°C，最大转速的 20%");
  await expect(page.getByRole("spinbutton", { name: "RPM 温度" })).toHaveValue("20");
  await expectNoFanWrites(page);
  await page.mouse.up();
  await expect(rpmPoint).toBeEnabled();
  const last = frame.getByRole("slider", { name: "第 10 级温度与转速", exact: true });
  await expect(last).toHaveAttribute("aria-valuetext", "85°C，最大转速的 100%");
  await expectNoFanWrites(page);
  await applyCurve(page).click();
  await expect(dialog).toBeHidden();
  await expect(custom).toBeChecked();
  await expect(page.getByRole("heading", { name: "风扇转速" })).toBeVisible();
  expect((await fanWrites(page)).map(item => item.command)).toEqual(["save_custom_fan_curves"]);
});
