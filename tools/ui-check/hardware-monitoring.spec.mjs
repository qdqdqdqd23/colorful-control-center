import { expect, test } from "@playwright/test";
import { MOCK_IPC } from "./mock-ipc.mjs";
import { openWorkspace } from "./workspace.mjs";

const demands = page => page.evaluate(() => window.__uiFixture.calls
  .filter(call => call.command === "update_hardware_monitoring").map(call => call.args.active));

test("模式卡片直接显示平台功耗及读取状态", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await expect(page.getByLabel("CPU 当前温度")).toHaveText("50 °C");
  const publish = platformPower => page.evaluate(platformPower => {
    window.__uiFixture.platformPower = platformPower;
    window.__uiFixture.cpuPackagePower = { kind: "measured", watts: 27 };
    const sample = window.__uiHardwareSnapshot();
    sample.nvidia.powerDrawW = 34;
    window.__uiEmitHardware(sample);
  }, platformPower);
  const modeCard = name => page.getByRole("region", { name, exact: true });
  const readout = name => modeCard(name).getByRole("group", { name: "整机平台功耗", exact: true });
  const watts = group => group.locator(".ccc-preset-power-reading");
  const current = readout("当前模式");
  await expect(current.getByText("整机平台功耗", { exact: true })).toHaveCount(0);
  await expect(current.getByText("暂无读数")).toBeVisible();
  await publish({ kind: "accessDenied" });
  await current.getByRole("button", { name: "以管理员运行", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: "以管理员运行", exact: true });
  await expect(confirm).toBeVisible();
  await confirm.getByRole("button", { name: "取消", exact: true }).click();
  await publish({ kind: "sampling" });
  await expect(current.getByText("采样中", { exact: true })).toBeVisible();
  await publish({ kind: "measured", watts: 128.408 });
  await expect(current).toHaveText("128.41 W");
  await publish({ kind: "unavailable" });
  await expect(current.getByText("暂无读数")).toBeVisible();
  await expect(watts(current)).toHaveCount(0);

  await openWorkspace(page, "性能与散热");
  const preset = readout("预设模式");
  await expect(preset.getByText("整机平台功耗", { exact: true })).toHaveCount(0);
  await publish({ kind: "measured", watts: 136.4 });
  await expect(preset).toHaveText("136.40 W");
  const presetCard = modeCard("预设模式");
  for (const [name, palette] of [["性能", "performance"], ["娱乐", "entertainment"]]) {
    if (palette === "entertainment") await presetCard.getByRole("radio", { name, exact: true }).click();
    await expect(presetCard.locator(".ccc-preset-artwork")).toHaveAttribute("data-preset-palette", palette);
    for (const width of [1440, 1000, 640, 360]) {
      await page.setViewportSize({ width, height: 720 });
      const layout = await preset.evaluate(reading => {
        const scene = reading.closest(".ccc-preset-scene");
        const outer = scene.getBoundingClientRect();
        const inner = reading.closest(".ccc-preset-power").getBoundingClientRect();
        const illustration = scene.querySelector(".ccc-preset-drawing").getBoundingClientRect();
        const title = scene.querySelector(".ccc-preset-current").getBoundingClientRect();
        const switcher = scene.parentElement.querySelector(".ccc-preset-switcher").getBoundingClientRect();
        const whole = getComputedStyle(reading.querySelector(".ccc-preset-power-reading > span"));
        const fraction = getComputedStyle(reading.querySelector(".ccc-preset-power-fraction"));
        return {
          right: Math.abs(outer.right - inner.right) < 1 && inner.left >= outer.left - 1,
          clearOfArt: [inner, title].every(box => box.right <= illustration.left || box.left >= illustration.right ||
            box.bottom <= illustration.top || box.top >= illustration.bottom),
          separateControls: switcher.top >= outer.bottom,
          sized: parseFloat(whole.fontSize) > parseFloat(fraction.fontSize),
          layers: [reading.closest(".ccc-preset-power"), scene.querySelector(".ccc-preset-current"), scene.querySelector(".ccc-preset-artwork")]
            .map(layer => getComputedStyle(layer).zIndex),
        };
      });
      expect(layout, `${name}，窗宽 ${width}px`).toEqual({
        right: true, clearOfArt: true, separateControls: true, sized: true, layers: ["0", "1", "2"],
      });
    }
  }
  await page.clock.fastForward(4_000);
  await expect(preset.getByText("暂无读数")).toBeVisible();
  await expect(watts(preset)).toHaveCount(0);
});

test("实时采样只在可见的监控页面订阅，监控页之间共享连接", async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await expect.poll(() => demands(page)).toEqual([true]);
  await openWorkspace(page, "性能与散热");
  await expect(page.getByRole("region", { name: "风扇实况" })).toBeVisible();
  expect(await demands(page)).toEqual([true]);
  await openWorkspace(page, "设置");
  await expect.poll(() => demands(page)).toEqual([true, false]);
  await openWorkspace(page, "概览");
  await expect.poll(() => demands(page)).toEqual([true, false, true]);

  const visibility = hidden => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value: hidden ? "hidden" : "visible" });
    document.dispatchEvent(new Event("visibilitychange"));
  };
  await page.evaluate(visibility, true);
  await expect.poll(() => demands(page)).toEqual([true, false, true, false]);
  await page.evaluate(visibility, false);
  await expect.poll(() => demands(page)).toEqual([true, false, true, false, true]);
  await expect(page.getByLabel("CPU 当前温度")).toHaveText("50 °C");
});

test("调校卡实时读数独立于草稿，停采和独显暂停时显示缺测", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await page.evaluate(() => { window.__uiFixture.power.runtime.coreOffsetMv = -25; });
  await openWorkspace(page, "性能与散热");
  const cpu = page.getByRole("region", { name: "CPU 调校", exact: true });
  const gpu = page.getByRole("region", { name: "GPU 调校", exact: true });
  await expect(cpu.getByRole("heading", { name: "CPU 调校", exact: true })).toBeVisible();
  await expect(gpu.getByRole("heading", { name: "GPU 调校", exact: true })).toBeVisible();
  await expect(cpu.getByRole("slider", { name: "核心电压偏移", exact: true })).toHaveAttribute("aria-valuetext", "-25 mV");
  const reading = (card, name) => card.locator("header").getByRole("group", { name, exact: true }).locator(".ccc-tuning-reading-value");
  const cpuFrequency = reading(cpu, "实时活跃频率");
  const cpuWatts = reading(cpu, "实时封装功耗");
  const gpuFrequency = reading(gpu, "实时核心频率");
  const gpuWatts = reading(gpu, "实时功耗");
  const budget = page.getByRole("region", { name: "功耗分配", exact: true });
  const limit = budget.getByRole("slider", { name: "持续功耗上限", exact: true });
  const offset = gpu.getByRole("slider", { name: "核心频率偏移", exact: true });
  await expect(cpuFrequency).toHaveText("2,900 MHz");
  await expect(cpuWatts).toHaveText("—");
  await expect(gpuFrequency).toHaveText("1,800 MHz");
  await expect(gpuWatts).toHaveText("—");
  await limit.fill("75");
  await offset.fill("50");
  const publish = (options = {}) => page.evaluate(({
    cpuPower = 33.24, cpuClock = 3125, cpuClockAge = 0, gpuClock = 1725, gpuPower = 42.75, gpuPaused = false, model, gpuId,
  }) => {
    const sample = window.__uiHardwareSnapshot();
    sample.cpuPackagePower = cpuPower === null ? { kind: "sampling" } : { kind: "measured", watts: cpuPower };
    sample.cpuUtility.clockMhz = cpuClock;
    sample.cpuUtility.sampledAtMs -= cpuClockAge;
    sample.nvidia.graphicsClockMhz = gpuClock;
    sample.nvidia.powerDrawW = gpuPower;
    if (model) sample.nvidia.name = model;
    if (gpuId) sample.nvidia.deviceUuid = gpuId;
    sample.nvidiaSuspended = gpuPaused;
    window.__uiEmitHardware(sample);
  }, options);
  await publish({ model: "NVIDIA Isolated GPU" });
  await expect(cpuFrequency).toHaveText("3,125 MHz");
  await expect(cpuWatts).toHaveText("33.2 W");
  await expect(gpuFrequency).toHaveText("1,725 MHz");
  await expect(gpuWatts).toHaveText("42.8 W");
  await expect(gpu.locator(".ccc-tuning-body").getByText(/实时.*功耗/)).toHaveCount(0);
  await publish({ cpuPower: 0, gpuPaused: true });
  await expect(cpuFrequency).toHaveText("3,125 MHz");
  await expect(cpuWatts).toHaveText("0 W");
  await expect(gpuFrequency).toHaveText("—");
  await expect(gpuWatts).toHaveText("—");
  await publish({ cpuClockAge: 2501, model: "另一张显卡" });
  await expect(cpuFrequency).toHaveText("—");
  await expect(cpuWatts).toHaveText("33.2 W");
  await expect(gpuFrequency).toHaveText("—");
  await expect(gpuWatts).toHaveText("—");
  await publish({ gpuId: "fixture-gpu-b", gpuPower: 88 });
  await expect(cpuFrequency).toHaveText("3,125 MHz");
  await expect(gpuFrequency).toHaveText("—");
  await expect(gpuWatts).toHaveText("—");
  await publish({ cpuPower: null, gpuClock: null, gpuPower: 0 });
  await expect(cpuFrequency).toHaveText("3,125 MHz");
  await expect(cpuWatts).toHaveText("—");
  await expect(gpuFrequency).toHaveText("—");
  await expect(gpuWatts).toHaveText("0 W");
  await publish({ gpuPower: null });
  await expect(gpuFrequency).toHaveText("1,725 MHz");
  await expect(gpuWatts).toHaveText("—");
  await page.evaluate(() => { window.__uiFixture.budget.gpu = null; });
  await page.clock.runFor(1_501);
  await expect(budget.getByLabel("显卡功耗上限读数", { exact: true })).toHaveCount(0);
  await publish();
  await expect(gpuFrequency).toHaveText("1,725 MHz");
  await expect(gpuWatts).toHaveText("42.8 W");
  await page.clock.fastForward(4_000);
  for (const value of [cpuFrequency, cpuWatts, gpuFrequency, gpuWatts]) await expect(value).toHaveText("—");
  await expect(limit).toHaveAttribute("aria-valuetext", "75 W");
  await expect(offset).toHaveAttribute("aria-valuetext", "50 MHz");
  const writes = await page.evaluate(() => window.__uiFixture.calls.filter(call => /^apply_|^save_/.test(call.command)));
  expect(writes).toEqual([]);
});

test("概览和 CPU 调校卡头共用近期有效活跃频率", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await page.evaluate(() => { window.__uiFixture.pauseHardwareSnapshots = true; });
  const overviewFrequency = page.getByLabel("活跃频率", { exact: true });
  const cpu = page.getByRole("region", { name: "CPU 调校", exact: true });
  const tuningFrequency = cpu.locator("header").getByRole("group", { name: "实时活跃频率", exact: true })
    .locator(".ccc-tuning-reading-value");
  const start = await page.evaluate(() => Date.now() + 10_000);
  const emit = (offset, clockMhz, cpuUtility = true) => page.evaluate(({ sampledAtMs, clockMhz, cpuUtility }) => {
    const base = window.__uiHardwareSnapshot();
    window.__uiEmitHardware({ ...base, sampledAtMs,
      cpuUtility: cpuUtility ? { sampledAtMs, clockMhz, valuePct: 45, maxActiveClockMhz: clockMhz } : null });
  }, { sampledAtMs: start + offset, clockMhz, cpuUtility });

  await emit(0, 2900);
  await expect(overviewFrequency).toHaveText("2900 MHz");
  await openWorkspace(page, "性能与散热");
  await expect(tuningFrequency).toHaveText("2,900 MHz");
  await emit(1000, null);
  await expect(tuningFrequency).toHaveText("2,900 MHz");
  await openWorkspace(page, "概览");
  await expect(overviewFrequency).toHaveText("2900 MHz");
  await emit(2000, 3266);
  await expect(overviewFrequency).toHaveText("3266 MHz");
  await openWorkspace(page, "性能与散热");
  await expect(tuningFrequency).toHaveText("3,266 MHz");
  await emit(4500, null);
  await expect(tuningFrequency).toHaveText("3,266 MHz");
  await emit(4501, null);
  await expect(tuningFrequency).toHaveText("—");
  await openWorkspace(page, "概览");
  await expect(overviewFrequency).toHaveText("—");
  await emit(5000, 3200);
  await emit(6000, null);
  await expect(overviewFrequency).toHaveText("3200 MHz");
  await openWorkspace(page, "性能与散热");
  await expect(tuningFrequency).toHaveText("3,200 MHz");
  await page.clock.fastForward(4_000);
  await expect(tuningFrequency).toHaveText("—");
  await openWorkspace(page, "概览");
  await expect(page.getByText("读数停滞", { exact: true })).toBeVisible();
  await expect(overviewFrequency).toHaveText("—");
  await emit(10_000, 3100);
  await openWorkspace(page, "性能与散热");
  await expect(tuningFrequency).toHaveText("3,100 MHz");
  await emit(11_000, null, false);
  await expect(tuningFrequency).toHaveText("—");
});

test("唤回托盘窗口时补齐 CPU、GPU 曲线和最新内存读数", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  const lines = page.locator("path.ccc-trend-line");
  const paths = () => lines.evaluateAll(nodes => nodes.map(node => node.getAttribute("d")));
  const memory = page.getByRole("meter", { name: "当前内存使用率", exact: true });
  await expect(lines).toHaveCount(2);
  await expect(memory).toHaveAttribute("aria-valuenow", "50");
  const before = await paths();
  await page.evaluate(() => window.__uiSetTrayHidden(true));

  await page.clock.fastForward(3_000);
  await page.evaluate(() => {
    const sample = window.__uiHardwareSnapshot();
    sample.fan.cpu.tempC = 68;
    sample.cpuUtility.clockMhz = 2_450;
    sample.nvidia.tempC = 78;
    sample.nvidia.graphicsClockMhz = 1_400;
    window.__uiEmitHardware(sample);
  });
  await page.clock.fastForward(2_000);
  await page.evaluate(() => window.__uiRecordMemory({ totalBytes: 16 * 1024 ** 3, availableBytes: 4 * 1024 ** 3 }));
  await page.clock.fastForward(1_000);
  await page.evaluate(() => window.__uiEmitHardware(window.__uiHardwareSnapshot()));
  expect(await paths()).toEqual(before);
  await expect(memory).toHaveAttribute("aria-valuenow", "50");

  await page.evaluate(() => window.__uiSetTrayHidden(false));
  await expect(page.locator('path[data-series="CPU"]')).toHaveAttribute("d", /L[\d.]+ 46\.667/);
  await expect(page.locator('path[data-series="GPU"]')).toHaveAttribute("d", /L[\d.]+ 35\.556/);
  await expect(memory).toHaveAttribute("aria-valuenow", "75");
  await expect(page.getByLabel("活跃频率", { exact: true })).toHaveText("2900 MHz");
  await expect(page.getByLabel("当前频率", { exact: true })).toHaveText("1800 MHz");
  expect(await demands(page)).toEqual([true]);
});

test("样本停滞时重新订阅并恢复，恢复后只保留一个监听入口", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await expect(page.getByLabel("CPU 当前温度")).toHaveText("50 °C");
  await page.clock.runFor(3100);
  await expect(page.getByText("读数停滞", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "重试", exact: true }).click();
  await expect.poll(() => demands(page)).toEqual([true, false, true]);
  await expect(page.getByText("读数停滞", { exact: true })).toHaveCount(0);
  const ipc = await page.evaluate(() => window.__uiFixture.calls.filter(call =>
    /plugin:event\|(listen|unlisten)/.test(call.command) && call.args.event === "hardware-monitoring"));
  const verbs = ipc.map(call => call.command).slice(-3);
  expect(verbs).toEqual(["plugin:event|listen", "plugin:event|unlisten", "plugin:event|listen"]);
});

test("首次采样未响应时显示重试，恢复后清除连接失败", async ({ page }) => {
  await page.clock.install();
  await page.addInitScript({ content: `${MOCK_IPC}; window.__uiFixture.pauseHardwareSnapshots = true;` });
  await page.goto("/");
  await expect.poll(() => demands(page)).toEqual([true]);
  await page.clock.runFor(3100);
  await expect(page.getByText("监控不可用", { exact: true })).toBeVisible();
  await page.evaluate(() => { window.__uiFixture.pauseHardwareSnapshots = false; });
  await page.getByRole("button", { name: "重试", exact: true }).click();
  await expect(page.getByLabel("CPU 当前温度")).toHaveText("50 °C");
  await expect(page.getByText("监控不可用", { exact: true })).toHaveCount(0);
});
