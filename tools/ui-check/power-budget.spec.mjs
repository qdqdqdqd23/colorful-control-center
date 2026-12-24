import { test, expect } from "@playwright/test";
import { MOCK_IPC } from "./mock-ipc.mjs";
import { openWorkspace } from "./workspace.mjs";

const region = (page, name) => page.getByRole("region", { name, exact: true });
const cpuCard = page => region(page, "CPU 调校");
const budgetCard = page => region(page, "功耗分配");
const platform = page => region(budgetCard(page), "整机功耗");
const cpu = page => region(budgetCard(page), "CPU 功耗上限");
const participate = page => cpu(page).getByRole("switch", { name: "参与功耗分配", exact: true });
const averageField = page => platform(page).getByRole("spinbutton", { name: "整机平均功耗目标（W）", exact: true });
const averageRail = page => platform(page).getByRole("slider", { name: "整机平均功耗目标", exact: true });
const totalLock = page => platform(page).getByRole("switch", { name: "锁定 CPU + GPU 功耗上限合计", exact: true });
const actions = page => region(budgetCard(page), "功耗分配操作");
const gpu = page => region(budgetCard(page), "GPU 功耗上限");
const button = (view, name) => view.getByRole("button", { name, exact: true });
const dialog = (page, name) => page.getByRole("dialog", { name, exact: true });
const calls = (page, name) => page.evaluate(name => window.__uiFixture.calls.filter(call => call.command === name), name);

test.beforeEach(async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
});

async function enableGpuFixture(page, withCpu = true) {
  await page.evaluate(withCpu => {
    const data = window.__uiFixture;
    data.power.msrRuntimeAvailable = withCpu;
    Object.assign(data.budget.gpu, { requestedMw: 110125, minMw: 5001, maxMw: 140000 });
    data.budget.gpuIssue = null;
  }, withCpu);
}

async function expectOneCpuPair(page) {
  await expect(page.getByRole("slider", { name: /持续.*上限|短时.*上限/ })).toHaveCount(2);
  await expect(cpu(page).getByRole("slider", { name: "持续功耗上限", exact: true })).toHaveCount(1);
  await expect(cpu(page).getByRole("slider", { name: "短时功耗上限", exact: true })).toHaveCount(1);
}

async function expectOnePreview(page) {
  await expect(button(page, "预览功耗分配")).toHaveCount(1);
  await expect(button(actions(page), "预览功耗分配")).toBeVisible();
}

async function preview(page) {
  await expectOnePreview(page);
  await button(actions(page), "预览功耗分配").click();
  const modal = dialog(page, "确认功耗分配");
  await expect(modal).toBeVisible();
  return modal;
}

async function restore(page, name = "停止并恢复功耗上限") {
  await expect(button(page, name)).toHaveCount(1);
  await button(actions(page), name).click();
  await button(dialog(page, name), "确认恢复").click();
}

test("只读独显显示实际执行上限，CPU 可单独启用、回读并恢复", async ({ page }) => {
  await page.evaluate(() => { window.__uiFixture.power.runtime.pl1W = 65.125; });
  await openWorkspace(page, "性能与散热");
  await expect(gpu(page).getByText("140 W", { exact: true })).toBeVisible();
  await expect(gpu(page).getByRole("switch")).toHaveCount(0);
  await expect(button(gpu(page), "以管理员身份重启")).toHaveCount(0);
  await expectOneCpuPair(page);
  await expect(cpu(page).getByRole("tab", { name: "即时调整" })).toHaveAttribute("aria-selected", "true");
  await expect(averageField(page)).toBeVisible();
  await expect(averageField(page)).toHaveAttribute("placeholder", "未设置");
  await expect(averageField(page)).toBeDisabled();
  await expect(averageRail(page)).toBeDisabled();
  await participate(page).check();
  await expectOneCpuPair(page);
  await expect(totalLock(page)).toHaveCount(0);
  await cpu(page).getByRole("slider", { name: "持续功耗上限" }).fill("52");
  await expect(cpu(page).getByText("65.125", { exact: true })).toBeVisible();
  await cpu(page).getByRole("tab", { name: "保存设置" }).click();
  await expectOneCpuPair(page);
  await expect(participate(page)).toHaveCount(0);
  await expect(averageField(page)).toBeEnabled();
  await expect(cpuCard(page).getByRole("tab", { name: "即时调整" })).toHaveAttribute("aria-selected", "true");
  await expect(cpu(page).getByRole("slider", { name: "持续功耗上限", exact: true })).toHaveValue("65");
  await cpu(page).getByRole("tab", { name: "即时调整" }).click();
  await expect(cpu(page).getByRole("slider", { name: "持续功耗上限", exact: true })).toHaveValue("52");
  await expect(button(budgetCard(page), "整机平均功耗目标")).toHaveCount(0);
  await expect(averageRail(page)).toHaveAttribute("aria-valuetext", "未设置");
  await averageField(page).fill("24.5");
  const modal = await preview(page);
  await expect(modal.getByText("性能", { exact: true })).toBeVisible();
  await expect(modal.getByText("65.125 → 52 W")).toBeVisible();
  await expect(modal.getByText("24.5 W")).toBeVisible();
  expect(await calls(page, "start_power_budget")).toHaveLength(0);
  await button(modal, "启用功耗分配").click();
  await expect(actions(page).getByRole("status")).toHaveText("功耗分配运行中");
  await expect(averageField(page)).toBeDisabled();
  await expect(averageField(page)).toHaveValue("24.5");
  await expectOneCpuPair(page);
  const manual = cpu(page).getByRole("slider", { name: "持续功耗上限", exact: true });
  await expect(manual).toHaveValue("52");
  await expect(manual).toBeDisabled();
  await expect(page.getByRole("slider", { name: "核心电压偏移" })).toBeEnabled();
  await expect(page.getByRole("slider", { name: "核心频率偏移" })).toBeEnabled();
  expect((await calls(page, "preview_power_budget"))[0].args.request).toEqual({
    cpu: { pl1W: 52, pl2W: 100 }, averageTargetW: 24.5, gpuLimitMw: null,
  });
  const stop = button(actions(page), "停止并恢复功耗上限");
  await stop.click();
  await button(dialog(page, "停止并恢复功耗上限"), "取消").click();
  expect(await calls(page, "stop_power_budget")).toHaveLength(0);
  await restore(page);
  await expect(manual).toBeEnabled();
  await expect(manual).toHaveValue("65");
  await expect(averageField(page)).toHaveValue("");
  await expect(averageField(page)).toBeDisabled();
  expect(await page.evaluate(() => window.__uiFixture.power.runtime.pl1W)).toBe(65.125);
  expect((await calls(page, "stop_power_budget"))[0].args).toEqual({ sessionId: 1 });
});

test("功耗与电压独立预览和提交，分配期间保留普通 CPU 功耗草稿", async ({ page }) => {
  await openWorkspace(page, "性能与散热");
  const sustained = cpu(page).getByRole("slider", { name: "持续功耗上限", exact: true });
  const review = region(cpu(page), "立即应用 · CPU · 应用更改");
  const voltageReview = region(cpuCard(page), "立即应用 · CPU 电压 · 应用更改");
  const voltage = cpuCard(page).getByRole("slider", { name: "核心电压偏移", exact: true });
  await sustained.fill("58");
  await expect(review.getByText("持续功耗上限", { exact: true })).toBeVisible();
  await voltage.fill("-12");
  await expect(voltageReview.getByText("核心电压偏移", { exact: true })).toBeVisible();
  await expect(voltageReview.getByText("持续功耗上限", { exact: true })).toHaveCount(0);
  await expect(review.getByText("核心电压偏移", { exact: true })).toHaveCount(0);
  await participate(page).check();
  await expect(sustained).toHaveValue("58");
  await sustained.fill("44");
  await expect(review).toHaveCount(0);
  await button(voltageReview, "应用更改").click();
  await expect(voltageReview).toHaveCount(0);
  const modal = await preview(page);
  await expect(modal.getByText("65 → 44 W")).toBeVisible();
  await button(modal, "取消").click();
  await participate(page).uncheck();
  await expect(sustained).toHaveValue("58");
  await expect(review.getByText("持续功耗上限", { exact: true })).toBeVisible();
  await expect(review.getByText("核心电压偏移", { exact: true })).toHaveCount(0);
  await voltage.fill("-20");
  await button(review, "应用更改").click();
  await expect(review).toHaveCount(0);
  await expect(voltage).toHaveValue("-20");
  await expect(voltageReview.getByText("-20 mV", { exact: true })).toBeVisible();
  expect((await calls(page, "apply_runtime_cpu")).map(call => call.args.controls)).toEqual([
    { pl1W: null, pl2W: null, coreOffsetMv: -12, gtOffsetMv: null },
    { pl1W: 58, pl2W: 100, coreOffsetMv: null, gtOffsetMv: null },
  ]);
  expect(await calls(page, "start_power_budget")).toHaveLength(0);
  expect(await page.evaluate(() => window.__uiFixture.power.runtime.pl1W)).toBe(58);
});

test("CPU 应用卡片只显示当前应用方式并保留另一份草稿", async ({ page }) => {
  await openWorkspace(page, "性能与散热");
  const card = cpuCard(page);
  const runtimeTab = card.getByRole("tab", { name: "即时调整", exact: true });
  const savedTab = card.getByRole("tab", { name: "保存设置", exact: true });
  const runtimeReview = region(card, "立即应用 · CPU 电压 · 应用更改");
  const savedReview = region(card, "保存设置 · CPU 电压 · 应用更改");
  const slider = card.getByRole("slider", { name: "核心电压偏移", exact: true });

  await slider.fill("-12");
  await expect(runtimeReview).toBeVisible();
  await expect(savedReview).toHaveCount(0);
  await savedTab.click();
  await expect(runtimeReview).toHaveCount(0);
  await slider.fill("-25");
  await expect(savedReview.getByText("-25 mV", { exact: true })).toBeVisible();
  await expect(runtimeReview).toHaveCount(0);

  await runtimeTab.click();
  await expect(slider).toHaveValue("-12");
  await expect(runtimeReview).toBeVisible();
  await expect(savedReview).toHaveCount(0);
  await savedTab.click();
  await expect(slider).toHaveValue("-25");
  await expect(savedReview).toBeVisible();
  await expect(runtimeReview).toHaveCount(0);
  expect(await calls(page, "apply_runtime_cpu")).toHaveLength(0);
  expect(await calls(page, "apply_saved_cpu")).toHaveLength(0);
});

test("缺少 CPU 读数时 GPU 可独立分配毫瓦级目标，并保留执行值", async ({ page }) => {
  await page.setViewportSize({ width: 640, height: 720 });
  await enableGpuFixture(page, false);
  await openWorkspace(page, "性能与散热");
  await cpu(page).getByRole("tab", { name: "即时调整" }).click();
  await expect(participate(page)).toBeDisabled();
  await gpu(page).getByRole("switch").check();
  const target = gpu(page).getByRole("spinbutton", { name: "GPU 设定上限（W）" });
  const rail = gpu(page).getByRole("slider", { name: "GPU 设定上限", exact: true });
  await expect(rail).toHaveAttribute("min", "5.001");
  await expect(rail).toHaveAttribute("max", "140");
  await expect(rail).toHaveAttribute("step", "0.001");
  await expect(target).toHaveValue("110.125");
  await target.fill("4");
  await expect(button(actions(page), "预览功耗分配")).toBeDisabled();
  await target.fill("89.062");
  await expect(rail).toHaveValue("89.062");
  expect(await gpu(page).evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  const modal = await preview(page);
  await expect(modal.getByText("110.125 W → 89.062 W")).toBeVisible();
  await expect(modal.getByText("隔离独显")).toBeVisible();
  await expect(modal.getByText("CPU 持续上限")).toHaveCount(0);
  await button(modal, "启用功耗分配").click();
  await expect(actions(page).getByRole("status")).toHaveText("功耗分配运行中");
  expect((await calls(page, "preview_power_budget"))[0].args.request).toEqual({ cpu: null, gpuLimitMw: 89062, averageTargetW: null });
  const readings = gpu(page).getByLabel("显卡功耗上限读数", { exact: true });
  await expect(readings.getByText("140 W", { exact: true })).toBeVisible();
  await expect(readings.getByText("89.062 W", { exact: true })).toBeVisible();
  expect(await gpu(page).evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await restore(page);
  await expect(gpu(page).getByText("110.125 W", { exact: true })).toBeVisible();
});

test("同卡组合 CPU 与 GPU 草稿，原厂模式变化后要求重新预览", async ({ page }) => {
  await enableGpuFixture(page);
  await openWorkspace(page, "性能与散热");
  await participate(page).check();
  await cpu(page).getByRole("slider", { name: "持续功耗上限" }).fill("54");
  await expectOnePreview(page);
  await gpu(page).getByRole("switch").check();
  await gpu(page).getByRole("spinbutton").fill("95");
  await expectOnePreview(page);
  const lock = totalLock(page);
  await expect(lock).not.toBeChecked();
  await lock.check();
  await gpu(page).getByRole("spinbutton").fill("95.875");
  let modal = await preview(page);
  await expect(modal.getByText("65 → 54 W")).toBeVisible();
  await expect(modal.getByText("110.125 W → 95 W")).toBeVisible();
  await expect(modal.getByText("149 W", { exact: true })).toBeVisible();
  await page.evaluate(() => {
    window.__uiFixture.performanceOptions.currentMode = 3;
    window.__uiEmit("hardware-controls-changed", null);
  });
  await expect(button(modal, "启用功耗分配")).toBeDisabled();
  await button(modal, "返回调整").click();
  modal = await preview(page);
  await expect(modal.getByText("娱乐", { exact: true })).toBeVisible();
  await page.evaluate(() => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = (command, args) => {
      if (command === "start_power_budget") window.__uiFixture.budget.gpu.requestedMw = 99000;
      return invoke(command, args);
    };
  });
  await button(modal, "启用功耗分配").click();
  await expect(actions(page).getByRole("alert")).toContainText("预览已过期");
  await expect(gpu(page).getByRole("switch", { name: "指定 GPU 功耗上限" })).toBeChecked();
  modal = await preview(page);
  await expect(modal.getByText("99 W → 95 W")).toBeVisible();
  await button(modal, "启用功耗分配").click();
  await expect(actions(page).getByRole("status")).toHaveText("功耗分配运行中");
  await expect(lock).toHaveCount(0);
  expect((await calls(page, "start_power_budget")).map(call => call.args.token)).toEqual([2, 3]);
});

test("平均目标不可达和恢复失败分别显示，可重试同一会话的恢复", async ({ page }) => {
  await openWorkspace(page, "性能与散热");
  await participate(page).check();
  await averageField(page).fill("48");
  await button(await preview(page), "启用功耗分配").click();
  await expect(actions(page).getByRole("status")).toHaveText("功耗分配运行中");
  await page.evaluate(() => {
    const budget = window.__uiFixture.budget;
    Object.assign(budget.status, { stage: "unreachable", detail: "CPU 已到达最低上限", averageW: 53.25, appliedCpu: { pl1W: 35, pl2W: 35 } });
    budget.stopError = "隔离设备暂时无法恢复原值";
    window.__uiEmit("hardware-controls-changed", null);
  });
  await expect(actions(page).getByRole("status")).toHaveText("整机平均目标暂时无法达到");
  await expect(actions(page).getByText("53.3 W")).toBeVisible();
  await restore(page);
  await expect(actions(page).getByRole("status")).toHaveText("功耗上限待恢复");
  await expect(actions(page).getByText("隔离设备暂时无法恢复原值")).toBeVisible();
  await page.evaluate(() => { window.__uiFixture.budget.stopError = null; });
  await restore(page, "重试恢复功耗上限");
  await expect(participate(page)).not.toBeChecked();
  expect((await calls(page, "stop_power_budget")).map(call => call.args.sessionId)).toEqual([1, 1]);
});

test("整机目标的空态、草稿和会话位置独立于实测功耗", async ({ page }) => {
  await page.clock.install();
  await openWorkspace(page, "性能与散热");
  const rail = averageRail(page);
  const field = averageField(page);
  const range = platform(page).locator(".ccc-range");
  const selected = range.locator(".ccc-range-thumb, .ccc-range-fill");
  await expect(rail).toBeDisabled();
  await expect(field).toHaveAttribute("placeholder", "未设置");
  await expect(rail).toHaveAttribute("aria-valuetext", "未设置");
  await expect(selected).toHaveCount(0);
  const reads = (await calls(page, "read_power_budget")).length;
  await page.evaluate(() => { window.__uiFixture.budget.platform.watts = 700; });
  await page.clock.fastForward(1600);
  await expect.poll(() => calls(page, "read_power_budget").then(items => items.length)).toBeGreaterThan(reads);
  await expect(rail).toHaveAttribute("min", "0.1");
  await expect(rail).toHaveAttribute("max", "300");
  await expect(selected).toHaveCount(0);

  await participate(page).check();
  await expect(rail).toBeEnabled();
  await expect(selected).toHaveCount(0);
  await field.press("Tab");
  await expect(rail).toBeFocused();
  await expect(range.locator(".ccc-range-track")).toHaveCSS("outline-style", "solid");
  await rail.press("Home");
  await expect(field).toHaveValue("0.1");
  await field.fill("120");
  await expect(rail).toHaveAttribute("aria-valuetext", "120 W");
  await expect(selected).toHaveCount(2);
  const position = await range.getAttribute("style");
  const modal = await preview(page);
  await page.evaluate(() => {
    const fixture = window.__uiFixture;
    const invoke = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command === "read_power_budget" && fixture.budget.status.stage === "running" && !fixture.releaseBudgetRead) {
        await new Promise(resolve => { fixture.releaseBudgetRead = resolve; });
      }
      return invoke(command, args);
    };
  });
  await button(modal, "启用功耗分配").click();
  await expect.poll(() => page.evaluate(() => typeof window.__uiFixture.releaseBudgetRead)).toBe("function");
  await expect(field).toBeDisabled();
  await expect(field).toHaveValue("120");
  await expect(range).toHaveAttribute("style", position);
  await page.evaluate(() => window.__uiFixture.releaseBudgetRead());
  await expect(actions(page).getByRole("status")).toHaveText("功耗分配运行中");
  await page.evaluate(() => {
    const { budget, power } = window.__uiFixture;
    budget.platform.watts = 490;
    budget.status.averageW = 135;
    power.runtime.pl2W = 45;
    window.__uiEmit("hardware-controls-changed", null);
  });
  await expect(actions(page).getByText("135.0 W")).toBeVisible();
  await expect(rail).toHaveAttribute("max", "300");
  await expect(rail).toBeDisabled();
  await expect(field).toHaveValue("120");
  await expect(range).toHaveAttribute("style", position);
  await restore(page);
  await expect(rail).toHaveAttribute("aria-valuetext", "未设置");
  await expect(selected).toHaveCount(0);
});

test("整机目标支持刻度外精确值，缺测时仍可清空", async ({ page }) => {
  await page.clock.install();
  await openWorkspace(page, "性能与散热");
  await participate(page).check();
  const rail = averageRail(page);
  const field = averageField(page);
  await field.fill(String(Number.MAX_VALUE));
  await expect(platform(page).getByText("目标超出滑轨刻度")).toBeVisible();
  await expect(platform(page).locator(".ccc-range-thumb, .ccc-range-fill")).toHaveCount(0);
  await expect(rail).toHaveAttribute("max", "300");
  await expect(field).toHaveValue(String(Number.MAX_VALUE));
  const modal = await preview(page);
  expect((await calls(page, "preview_power_budget")).at(-1).args.request.averageTargetW).toBe(Number.MAX_VALUE);
  await button(modal, "取消").click();
  await field.fill("0.00001");
  await expect(rail).toHaveAttribute("min", "0.1");
  await expect(rail).toHaveAttribute("aria-valuetext", "目标超出滑轨刻度");
  await expect(field).toHaveValue("0.00001");
  await page.evaluate(() => { window.__uiFixture.budget.platform = { kind: "unavailable" }; });
  await page.clock.fastForward(1600);
  await expect(rail).toBeDisabled();
  await expect(field).toBeEnabled();
  await field.fill("");
  await expect(rail).toHaveAttribute("aria-valuetext", "未设置");
  await preview(page);
  expect((await calls(page, "preview_power_budget")).at(-1).args.request.averageTargetW).toBeNull();
  expect(await calls(page, "start_power_budget")).toHaveLength(0);
});

test("预览捕获另一张同型号显卡时，等待读数刷新期间也无法确认", async ({ page }) => {
  await enableGpuFixture(page);
  await openWorkspace(page, "性能与散热");
  await gpu(page).getByRole("switch").check();
  await gpu(page).getByRole("spinbutton").fill("88.5");
  await page.evaluate(() => {
    const data = window.__uiFixture;
    const original = data.budget.gpu.id;
    const invoke = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command === "preview_power_budget") data.budget.gpu.id = "second-identical-gpu";
      const value = await invoke(command, args);
      if (command === "read_power_budget") value.gpu.id = original;
      return value;
    };
  });
  const modal = await preview(page);
  await expect(modal.getByRole("alert")).toContainText("目标独显已更换");
  await expect(button(modal, "启用功耗分配")).toBeDisabled();
  expect(await calls(page, "start_power_budget")).toHaveLength(0);
});

test("断电自动结束会话后，轮询恢复 CPU 即时读数并显示停止原因", async ({ page }) => {
  await page.clock.install();
  await openWorkspace(page, "性能与散热");
  await participate(page).check();
  await cpu(page).getByRole("slider", { name: "持续功耗上限" }).fill("45");
  await button(await preview(page), "启用功耗分配").click();
  const manual = cpu(page).getByRole("slider", { name: "持续功耗上限", exact: true });
  await expect(manual).toHaveValue("45");
  await page.evaluate(() => {
    const data = window.__uiFixture;
    data.battery.power.acOnline = false;
    Object.assign(data.power.runtime, data.budget.session.cpuBefore);
    data.budget.session = null;
    data.budget.status = { stage: "idle", sessionId: null, active: null, averageW: null, appliedCpu: null, ownsPl1: false, ownsPl2: false, detail: "交流供电已中断" };
  });
  await page.clock.fastForward(1600);
  await expect(actions(page).getByText("交流供电已中断")).toBeVisible();
  await expect(participate(page)).toBeDisabled();
  await expect(manual).toBeEnabled();
  await expect(manual).toHaveValue("65");
  expect(await calls(page, "stop_power_budget")).toHaveLength(0);
});

test("按实际权限显示管理员入口，切走页面后停止轮询", async ({ page }) => {
  await page.clock.install();
  await enableGpuFixture(page);
  await page.evaluate(() => {
    Object.assign(window.__uiFixture.budget, { gpuAccessDenied: true, gpuIssue: "调整独显功耗上限需要管理员权限", platform: { kind: "accessDenied" } });
  });
  await openWorkspace(page, "性能与散热");
  await expect(gpu(page).getByRole("switch", { name: "指定 GPU 功耗上限" })).toBeDisabled();
  await expect(gpu(page).getByRole("spinbutton", { name: "GPU 设定上限（W）" })).toBeDisabled();
  await participate(page).check();
  await expect(averageField(page)).toBeDisabled();
  await expect(averageRail(page)).toBeDisabled();
  await expect(button(actions(page), "预览功耗分配")).toBeEnabled();
  await expect(button(budgetCard(page), "以管理员身份重启")).toHaveCount(1);
  await button(budgetCard(page), "以管理员身份重启").click();
  await expect(dialog(page, "以管理员运行")).toBeVisible();
  await button(dialog(page, "以管理员运行"), "取消").click();
  await openWorkspace(page, "概览");
  const reads = await calls(page, "read_power_budget");
  await page.clock.fastForward(12000);
  expect(await calls(page, "read_power_budget")).toHaveLength(reads.length);
});

test("恢复记录无法读取时展示诊断并允许重读，未确认会话不能提交恢复", async ({ page }) => {
  await page.evaluate(() => {
    Object.assign(window.__uiFixture.budget.status, { stage: "recovery", detail: "隔离恢复记录格式无效" });
  });
  await openWorkspace(page, "性能与散热");
  await expect(actions(page).getByRole("alert")).toHaveText("隔离恢复记录格式无效");
  await expect(participate(page)).toBeDisabled();
  await expect(cpu(page).getByText(/当前仅设置了 GPU/)).toHaveCount(0);
  await expect(button(actions(page), "重试恢复功耗上限")).toHaveCount(0);
  const reads = await calls(page, "read_power_budget");
  await button(actions(page), "重新读取恢复状态").click();
  await expect.poll(() => calls(page, "read_power_budget").then(items => items.length)).toBeGreaterThan(reads.length);
  expect(await calls(page, "stop_power_budget")).toHaveLength(0);
});

for (const fixture of [
  { held: "短时功耗上限", free: "持续功耗上限", pl1W: 165, pl2W: 80.75, desired: "120", clamped: 80, ownsPl1: false },
  { held: "持续功耗上限", free: "短时功耗上限", pl1W: 57.25, pl2W: 54, desired: "36", clamped: 58, ownsPl1: true },
]) test(`恢复仅持有${fixture.held}时可单独修正${fixture.free}，依照当前持有值限幅`, async ({ page }) => {
  await openWorkspace(page, "性能与散热");
  await participate(page).check();
  await button(await preview(page), "启用功耗分配").click();
  const panel = cpu(page);
  const held = panel.getByRole("slider", { name: fixture.held, exact: true });
  const free = panel.getByRole("slider", { name: fixture.free, exact: true });
  await expect(held).toBeDisabled();
  await expect(free).toBeDisabled();
  await page.evaluate(({ pl1W, pl2W, ownsPl1 }) => {
    const data = window.__uiFixture;
    data.power.runtime = { ...data.power.runtime, pl1W, pl2W };
    Object.assign(data.budget.status, { stage: "recovery", appliedCpu: null, ownsPl1, ownsPl2: !ownsPl1,
      detail: "修正外部修改的功耗上限后可恢复" });
  }, fixture);
  await expect(actions(page).getByRole("status")).toHaveText("功耗上限待恢复");
  await expect(held).toHaveAttribute("aria-valuetext", `${fixture.ownsPl1 ? fixture.pl1W : fixture.pl2W} W`);
  await expect(free).toBeEnabled();
  await expect(held).toBeDisabled();
  await free.fill(fixture.desired);
  await expect(free).toHaveValue(String(fixture.clamped));
  const review = region(page, "立即应用 · CPU · 应用更改");
  await expect(review.getByText(fixture.free, { exact: true })).toBeVisible();
  await expect(review.getByText(fixture.held, { exact: true })).toHaveCount(0);
  await button(review, "应用更改").click();
  await expect(review).toHaveCount(0);
  expect((await calls(page, "apply_runtime_cpu")).map(call => call.args.controls)).toEqual([{
    pl1W: fixture.ownsPl1 ? null : fixture.clamped, pl2W: fixture.ownsPl1 ? fixture.clamped : null, coreOffsetMv: null, gtOffsetMv: null,
  }]);
});
