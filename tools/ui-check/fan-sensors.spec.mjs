import { test, expect } from "@playwright/test";
import { MOCK_IPC } from "./mock-ipc.mjs";
import { expectSeriesGradient } from "./series-gradient.mjs";
import { openWorkspace } from "./workspace.mjs";

test("性能与散热移除除尘入口，风扇档位仍可切换并回读", async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await openWorkspace(page, "性能与散热");
  const workspace = page.getByRole("main", { name: "性能与散热", exact: true });
  const cooling = workspace.getByRole("region", { name: "散热控制", exact: true });
  const auto = cooling.getByRole("radio", { name: "自动", exact: true });
  const fullSpeed = cooling.getByRole("radio", { name: "全速", exact: true });
  await expect(auto).toBeChecked();
  await expect(workspace.getByRole("region", { name: "风扇除尘", exact: true })).toHaveCount(0);
  await fullSpeed.click();
  await expect(fullSpeed).toBeChecked();
  await auto.click();
  await expect(auto).toBeChecked();
  await expect(cooling.getByRole("slider", { name: "加速偏移", exact: true })).toBeEnabled();

  const { calls, faults } = await page.evaluate(() => window.__uiFixture);
  expect(calls.filter(({ command }) => /^(read|start|apply|restore)_fan_dust(?:_schedule)?$/.test(command))).toEqual([]);
  expect(calls.filter(({ command }) => command === "set_fan_mode").map(({ args }) => args.request.mode)).toEqual([1, 0]);
  expect(faults).toEqual([]);
});

// 读数和表盘各有自己的空间。
const readingClearsDial = gauges => gauges.locator(".ccc-fan-dial").evaluateAll(dials => dials.every(dial => {
  const reading = dial.querySelector(".ccc-fan-dial-reading").getBoundingClientRect();
  return [...dial.querySelectorAll(".ccc-fan-dial-scale, .ccc-fan-dial-tick, .ccc-fan-dial-band, .ccc-fan-dial-needle")]
    .every(mark => { const bounds = mark.getBoundingClientRect();
      return bounds.bottom <= reading.top || bounds.top >= reading.bottom || bounds.right <= reading.left || bounds.left >= reading.right; });
}));

test("叶轮跟随各路转速连续调速，整数千转跨档高亮", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.setViewportSize({ width: 1500, height: 960 });
  await page.addInitScript({ content: `${MOCK_IPC}; window.__uiFixture.preferences.motion = "system";` });
  await page.goto("/");
  await openWorkspace(page, "性能与散热");
  const gauges = page.locator(".ccc-fan-speed");
  const cpu = gauges.getByRole("group", { name: "CPU 实况" });
  const gpu = gauges.getByRole("group", { name: "GPU 1 实况" });
  const rotor = cpu.locator(".ccc-fan-impeller");
  const speed = wheel => wheel.evaluate(el => el.getAnimations()[0]?.playbackRate ?? 0);
  const emit = rpm => page.evaluate(rpm => {
    const sample = window.__uiHardwareSnapshot();
    Object.assign(sample.fan.cpu, { rpm, tempC: 99 });
    Object.assign(sample.fan.gpu1, { rpm: 4667, tempC: 92 });
    window.__uiEmitHardware(sample);
  }, rpm);
  await gauges.scrollIntoViewIfNeeded();
  await emit(5999);
  await expect(rotor.locator(":scope > path")).toHaveCount(5);
  expect(await readingClearsDial(gauges)).toBe(true);
  const beside = await cpu.locator(".ccc-fan-dial").evaluate(dial => {
    const reading = dial.querySelector(".ccc-fan-dial-reading").getBoundingClientRect();
    const face = dial.querySelector(":scope > svg").getBoundingClientRect();
    return face.bottom > reading.top && face.left >= reading.right;
  });
  expect(beside).toBe(true);
  await expect(cpu.locator("[data-band] text")).toHaveText("5");
  await expect.poll(() => speed(rotor)).toBeGreaterThan(1);
  const rotation = await rotor.evaluateHandle(el => el.getAnimations()[0]);
  const before = await speed(rotor);
  await emit(6091);
  await expect(cpu.locator("[data-band] text")).toHaveText("6");
  await expect(gpu.locator("[data-band] text")).toHaveText("4");
  await expect.poll(() => speed(rotor)).toBeGreaterThan(before);
  expect(await rotor.evaluate((el, prior) => el.getAnimations()[0] === prior, rotation)).toBe(true);
  expect(await speed(rotor)).toBeGreaterThan(await speed(gpu.locator(".ccc-fan-impeller")));
  await gauges.screenshot({ path: test.info().outputPath("fan-6091-4667.png") });
  await page.evaluate(() => { document.documentElement.dataset.motion = "reduce"; });
  await expect.poll(() => speed(rotor)).toBe(0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.evaluate(() => { delete document.documentElement.dataset.motion; });
  await expect.poll(() => speed(rotor)).toBe(0);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await emit(6000);
  await expect.poll(() => speed(rotor)).toBeGreaterThan(1);
  await expect(cpu.getByText("上次转速")).toBeVisible();
  await expect(cpu.getByRole("img", { name: /近 60 秒转速/ })).toContainText("截至上次采样");
  await expect(cpu.getByRole("meter")).toHaveCSS("filter", "grayscale(1)");
  await expect.poll(() => speed(rotor)).toBe(0);
  await emit(0);
  await expect(cpu.locator("[data-band] text")).toHaveText("0");
  await expect(cpu.locator(".ccc-fan-dial-value")).toHaveText("0");
  await expect.poll(() => speed(rotor)).toBe(0);
  await emit(850);
  await expect(cpu.locator(".ccc-fan-dial-value")).toHaveText("850");
  await expect(cpu.locator(".ccc-fan-dial-tail")).toHaveCount(0);
  await page.emulateMedia({ forcedColors: "active" });
  await emit(6091);
  const arc = cpu.locator(".ccc-fan-dial-fill");
  await expect(arc).toHaveCSS("forced-color-adjust", "none");
  await expect(arc).toHaveCSS("stroke", await cpu.locator(".ccc-fan-dial-band").evaluate(el => getComputedStyle(el).fill));
});

test("风扇趋势截取实测 60 秒并保留缺口，宽窄卡片按草图回流", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 1024 });
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await openWorkspace(page, "性能与散热");
  const cpu = page.getByRole("group", { name: "CPU 实况", exact: true });
  const gpu = page.getByRole("group", { name: "GPU 1 实况", exact: true });
  await page.evaluate(() => {
    const current = window.__uiHardwareSnapshot();
    for (const [offset, rpm] of [[-61000, 2000], [-60000, 1200], [-58000, 1300], [-57000, null],
      [-56000, 1400], [-54000, 1450], [-4000, 1700], [0, 1800]]) {
      const sample = structuredClone(current);
      sample.sampledAtMs += offset;
      sample.fan.cpu.rpm = rpm;
      sample.fan.gpu1.rpm = offset < -4000 ? null : 1500;
      window.__uiEmitHardware(sample);
    }
  });
  const trend = cpu.getByRole("img", { name: "CPU 近 60 秒转速", exact: true });
  await expect(trend.locator(".ccc-fan-trend-line")).toHaveAttribute("d",
    /^M0\.000 \S+ L3\.333 \S+ M6\.667 \S+ L10\.000 \S+ M93\.333 \S+ L100\.000 \S+$/);
  await expect(cpu.getByRole("meter")).toHaveAttribute("aria-valuetext", "1800 RPM");
  await expect(trend.locator(".ccc-fan-trend-point")).toHaveCSS("left", await trend.locator(".ccc-fan-trend-plot")
    .evaluate(node => getComputedStyle(node).width));
  await expect(gpu.getByRole("img", { name: "GPU 1 近 60 秒转速", exact: true }).locator(".ccc-fan-trend-line"))
    .toHaveAttribute("d", /^M93\.333 (\S+) L100\.000 \1$/);
  for (const width of [1440, 360]) {
    await page.setViewportSize({ width, height: 1024 });
    const [reading, face, chart] = await Promise.all([
      cpu.locator(".ccc-fan-dial-reading").boundingBox(), cpu.getByRole("meter").locator(":scope > svg").boundingBox(),
      trend.boundingBox(),
    ]);
    expect(chart.y).toBeGreaterThanOrEqual(reading.y + reading.height);
    if (width === 1440) expect(chart.x + chart.width).toBeLessThan(face.x);
    else {
      expect(chart.y).toBeGreaterThanOrEqual(face.y + face.height);
      expect(chart.x + chart.width).toBeCloseTo(face.x + face.width, 0);
    }
  }
});

async function expectScrollableRpmFields(dialog) {
  const plot = dialog.locator(".ccc-plot-frame");
  const fields = dialog.locator(".ccc-fan-fields");
  const viewport = dialog.locator(".ccc-dialog-body > .ccc-scroll-viewport");
  await expect(plot).toBeInViewport({ ratio: 1 });
  const [plotBox, pointsBox] = await Promise.all([plot.boundingBox(), fields.boundingBox()]);
  expect(pointsBox.y).toBeCloseTo(plotBox.y, 0);
  expect(pointsBox.y + pointsBox.height).toBeCloseTo(plotBox.y + plotBox.height, 0);
  expect(await viewport.evaluate(node => node.scrollHeight)).toBe(await viewport.evaluate(node => node.clientHeight));
  const lastLevel = fields.getByRole("group", { name: "系统 曲线点", exact: true })
    .getByRole("combobox", { name: "选择 RPM 级别" });
  await expect(lastLevel).not.toBeInViewport();
  await fields.getByRole("group", { name: "GPU 2 曲线点", exact: true })
    .getByRole("spinbutton", { name: "RPM 转速" }).press("Tab");
  await expect(lastLevel).toBeFocused();
  await expect(lastLevel).toBeInViewport({ ratio: 1 });
  expect(await fields.evaluate(node => node.scrollTop)).toBeGreaterThan(0);
  expect(await plot.boundingBox()).toEqual(plotBox);
}

test("各路实测转速共用环形刻度，自定义档从编辑入口应用曲线", async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await page.evaluate(() => {
    const fan = window.__uiFixture.fan;
    window.__uiFixture.fanKind = "rpmTable";
    fan.rpmFans = ["cpu", "gpu1", "gpu2", "sys"].map(id => ({ id, maximumRpm: 6000,
      points: Array.from({ length: 10 }, (_, index) => {
        const rpm = index === 9 ? 6000 : 60 * (28 + 8 * index);
        return { tempC: 30 + 7 * index, rpm, downTempC: index ? 24 + 7 * index : 0, downRpm: rpm };
      }) }));
  });
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制", exact: true });
  const readings = name => panel.getByRole("group", { name: `${name} 实况` });
  const meter = name => readings(name).getByRole("meter");
  const gauges = page.locator(".ccc-fan-workspace .ccc-fan-speed-grid");
  await expect(gauges.getByRole("group")).toHaveCount(4);
  await expect(meter("CPU")).toHaveAttribute("aria-valuetext", "1800 RPM");
  await expect(meter("CPU")).toHaveAttribute("aria-valuemax", "6");
  await expect(meter("CPU").locator("svg text")).toHaveText(["0", "1", "2", "3", "4", "5", "6"]);
  await expect(meter("CPU").locator(".ccc-fan-dial-reading")).toHaveText("1800");
  await expect(meter("CPU").locator(".ccc-fan-dial-tail")).toHaveText("800");
  const labelsFit = await meter("CPU").locator("svg").evaluate(svg => {
    const frame = svg.viewBox.baseVal;
    return [...svg.querySelectorAll("text")].every(label => {
      const bounds = label.getBBox();
      return bounds.x >= frame.x && bounds.x + bounds.width <= frame.x + frame.width &&
        bounds.y >= frame.y && bounds.y + bounds.height <= frame.y + frame.height;
    });
  });
  expect(labelsFit).toBe(true);
  await expect(panel.locator(".ccc-plot-draft")).toHaveCount(0);
  await page.evaluate(() => {
    const current = window.__uiHardwareSnapshot();
    for (let index = 0; index <= 60; index++) {
      const sample = structuredClone(current);
      sample.sampledAtMs -= (60 - index) * 5000;
      const variation = Math.round(Math.sin(index * Math.PI / 15) * 300);
      sample.fan.cpu.rpm = 1800 + variation;
      sample.fan.gpu1 = { tempC: 57, rpm: 1500 - variation, dutyPct: null };
      sample.fan.gpu2 = { tempC: 62, rpm: index === 30 ? 6200 : 4321 + variation, dutyPct: 45 };
      sample.fan.sys = { tempC: 37, rpm: 0, dutyPct: 0 };
      window.__uiEmitHardware(sample);
    }
  });
  for (const [name, temperature, value, tail] of [["GPU 1", 57, 1.5, "500"], ["GPU 2", 62, 4.321, "321"], ["系统", 37, 0, null]]) {
    await expect(readings(name)).toContainText(`${temperature} °C`);
    await expect(meter(name)).toHaveAttribute("aria-valuenow", String(value));
    await expect(meter(name)).toHaveAttribute("aria-valuetext", `${Math.round(value * 1000)} RPM`);
    await expect(meter(name).locator(".ccc-fan-dial-value")).toHaveText(String(Math.round(value * 1000)));
    const remainder = meter(name).locator(".ccc-fan-dial-tail");
    if (tail === null) await expect(remainder).toHaveCount(0);
    else await expect(remainder).toHaveText(tail);
    await expect(meter(name).locator("[data-band] text")).toHaveText(String(Math.floor(value)));
    await expect(meter(name)).toHaveAttribute("aria-valuemax", "7");
  }
  await expect(meter("CPU").locator(".ccc-fan-dial-scale")).toHaveText(["0", "1", "2", "3", "4", "5", "6", "7"]);
  const gpuArc = meter("GPU 1").locator(".ccc-fan-dial-fill");
  await expectSeriesGradient(gpuArc, "stroke", "dial-gpu1");
  expect(parseFloat(await gpuArc.getAttribute("stroke-dasharray"))).toBeCloseTo(1500 / 7000 * 100);
  await expect(meter("系统").locator(".ccc-fan-dial-fill")).toHaveCount(0);
  await expect(meter("系统").locator(".ccc-fan-dial-needle")).toHaveAttribute("transform", "rotate(-225 90 82)");
  expect(await readingClearsDial(gauges)).toBe(true);
  await gauges.screenshot({ path: test.info().outputPath("fan-speed-gauges.png") });
  const dialog = page.getByRole("dialog", { name: "风扇曲线", exact: true });
  const rpmField = name => dialog.getByRole("group", { name: `${name} 曲线点` }).getByRole("spinbutton", { name: "RPM 转速" });
  await expect(rpmField("GPU 2")).toHaveCount(0);
  const custom = panel.getByRole("radio", { name: "自定义", exact: true });
  const auto = panel.getByRole("radio", { name: "自动", exact: true });
  await expect(auto).toBeChecked();
  await page.setViewportSize({ width: 1000, height: 560 });
  await panel.getByRole("button", { name: "编辑曲线", exact: true }).click();
  await expect(gauges).toBeVisible();
  await expect(dialog.locator(".ccc-plot-draft")).toHaveCount(4);
  await expectSeriesGradient(dialog.getByRole("group", { name: "GPU 1 风扇曲线" }).locator(".ccc-plot-draft"), "stroke", "curve-gpu1");
  await expectScrollableRpmFields(dialog);
  await rpmField("GPU 2").fill("33");
  await rpmField("GPU 2").press("Enter");
  await expect(rpmField("CPU")).toHaveValue("28");
  await expect(dialog.locator(".ccc-plot-current")).toHaveCount(1);
  await dialog.getByRole("button", { name: "应用", exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(gauges).toBeVisible();
  await expect(auto).toBeChecked();
  const actualRpm = () => page.evaluate(() => window.__uiFixture.fan.rpmFans.find(fan => fan.id === "gpu2").points[0].rpm);
  expect(await actualRpm()).toBe(1680);
  await custom.click();
  await expect(custom).toBeChecked();
  await expect.poll(actualRpm).toBe(1980);
  const calls = await page.evaluate(() => window.__uiFixture.calls.filter(call => /^(save_custom_fan_curves|set_fan_mode)$/.test(call.command)));
  expect(calls.map(call => call.command)).toEqual(["save_custom_fan_curves", "set_fan_mode"]);
  expect(calls[1].args.request).toEqual({ mode: 6, expectedRevision: expect.any(String), customRevision: expect.any(String) });
  expect(Object.keys(calls[0].args.changes.curves)).toEqual(["gpu2"]);

  await panel.getByRole("radio", { name: "自动", exact: true }).click();
  await expect(gauges).toBeVisible();
  await expect(meter("GPU 1")).toHaveAttribute("aria-valuenow", "1.5");
  await expect(rpmField("GPU 2")).toHaveCount(0);

  await page.evaluate(async () => {
    const sample = window.__uiHardwareSnapshot();
    sample.sampledAtMs += 100;
    window.__uiEmitHardware(sample);
  });
  for (const name of ["系统", "GPU 2"]) {
    const empty = readings(name).getByRole("img", { name: `${name} 转速未读取` });
    await expect(empty.locator(".ccc-fan-dial-value")).toHaveText("—");
    await expect(empty.locator(".ccc-fan-dial-needle")).toHaveCount(0);
    await expect(empty.locator("[data-band], [data-running]")).toHaveCount(0);
    await expect(readings(name).locator("dd")).toHaveText("—");
  }
});

test("点击两条曲线分别高亮和聚焦点位，Tab 进入另一路点位输入时切换高亮通道", async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await page.evaluate(() => {
    window.__uiFixture.fan.currentMode = 6;
    window.__uiFixture.fan.fans.push({ id: "gpu1", present: true, t1: 38, d1Pct: 18,
      t2: 50, d2Pct: 30, t3: 78, d3Pct: 48, t4: 99, d4Pct: 100 });
  });
  await openWorkspace(page, "性能与散热");
  const workspace = page.getByRole("dialog", { name: "风扇曲线", exact: true });
  await page.getByRole("button", { name: "编辑曲线", exact: true }).click();
  const plot = workspace.locator(".ccc-plot");
  const fields = name => workspace.getByRole("group", { name: `${name} 曲线点` });
  const curve = name => workspace.getByRole("group", { name: `${name} 风扇曲线` });
  for (const [name, duty] of [["CPU", 50 + 49 / 3], ["GPU 1", 30 + 18 * 20 / 28]]) {
    await plot.scrollIntoViewIfNeeded();
    const box = await plot.boundingBox();
    await page.mouse.click(box.x + box.width * 0.70, box.y + box.height * (1 - duty / 100));
    await expect(curve(name)).toHaveAttribute("data-front", "true");
    await expect(fields(name)).toBeFocused();
    await expect(fields(name)).toHaveAttribute("data-selected", "true");
    await expect(curve(name).locator(".ccc-plot-draft")).toHaveCSS("stroke-width", "3px");
  }
  await expect(workspace.locator(".ccc-plot-draft:visible")).toHaveCount(2);
  await workspace.screenshot({ path: "target/ui-check/fan-curve-selection.png" });
  await fields("CPU").getByRole("spinbutton", { name: "T4 温度" }).focus();
  await expect(curve("CPU")).toHaveAttribute("data-front", "true");
  await expect(curve("GPU 1")).not.toHaveAttribute("data-front", "true");
  await page.keyboard.press("Tab");
  await expect(fields("GPU 1").getByRole("spinbutton", { name: "T1 温度" })).toBeFocused();
  await expect(fields("GPU 1")).toHaveAttribute("data-selected", "true");
  await expect(curve("GPU 1")).toHaveAttribute("data-front", "true");
  await expect(curve("CPU")).not.toHaveAttribute("data-front", "true");
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(call => /^apply_(fan|rpm_fan)/.test(call.command)))).toEqual([]);
});

test("设备拒绝自定义档切换时保留实测表盘", async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
  await openWorkspace(page, "性能与散热");
  const panel = page.getByRole("region", { name: "散热控制" });
  await page.evaluate(() => { window.__uiFixture.fanWriteFault = "set_fan_mode"; });
  await panel.getByRole("radio", { name: "自定义", exact: true }).click();
  await expect(panel.getByRole("alert")).toContainText("隔离风扇写入失败");
  await expect(panel.getByRole("radio", { name: "自动", exact: true })).toBeChecked();
  await expect(panel.getByRole("heading", { name: "风扇转速", exact: true })).toBeVisible();
  await expect(panel.getByRole("spinbutton", { name: "T2 风扇强度" })).toHaveCount(0);
});
