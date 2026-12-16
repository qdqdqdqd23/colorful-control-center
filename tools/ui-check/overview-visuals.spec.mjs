import { test, expect } from "@playwright/test";
import { MOCK_IPC } from "./mock-ipc.mjs";
import { sampleMemory } from "./monitoring-fixture.mjs";
import { expectSeriesGradient } from "./series-gradient.mjs";

const overview = page => page.getByRole("region", { name: "概览", exact: true });
const sensor = (page, part) => overview(page).getByRole("region", { name: `${part} 运行读数`, exact: true });
const temperature = (page, part) => sensor(page, part).getByRole("img", { name: new RegExp(`^${part} 最近 5 分钟温度趋势`) });
const memory = page => page.getByRole("region", { name: "系统内存概览", exact: true });
const storage = page => page.getByRole("region", { name: "本地存储概览", exact: true });

function volume(mount, label, totalBytes, availableBytes) {
  return { mount, label, fileSystem: "NTFS", capacity: { totalBytes, availableBytes } };
}

const MB = 1024 ** 2, GB = 1024 ** 3, TB = 1024 ** 4;
const volumes = [
  volume("C:", "系统", 460 * GB, 213 * GB),
  volume("D:", "恢复工具", 922 * MB, 852 * MB),
  volume("E:", null, TB, TB),
  volume("F:", "非常长的卷标".repeat(7), 500 * GB, 300 * GB),
  volume("I:", "维护", 4096, 2048),
  volume("R:", "离线卷", 0, 0),
];

async function setup(page, storageVolumes = volumes, cpuOverrides = {}) {
  await page.addInitScript({ content: MOCK_IPC });
  await page.addInitScript(({ storageVolumes, cpuOverrides }) => {
    const original = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = async (command, args) => {
      const reply = await original(command, args);
      if (command === "read_system_inventory") return { ...reply, cpu: { ...reply.cpu, ...cpuOverrides }, volumes: storageVolumes };
      return reply;
    };
  }, { storageVolumes, cpuOverrides });
  await page.goto("/");
}

function publishMode(page, value) {
  return page.evaluate(async value => {
    const sample = window.__uiHardwareSnapshot();
    window.__uiEmitHardware({ ...sample, oemPowerMode: value });
  }, value);
}

test("其他型号 CPU 显示 Windows 报告频率并标明来源", async ({ page }) => {
  await setup(page, volumes, { vendor: "amd", name: "AMD Ryzen Fixture",
    windowsMaxClockMhz: 3800 });
  await page.getByRole("button", { name: "CPU 规格", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "CPU 硬件参数", exact: true });
  const fact = label => dialog.locator(".ccc-fact-row").filter({ has: page.getByText(label, { exact: true }) }).locator("dd");
  await expect(fact("Windows 报告频率")).toHaveText("3.8 GHz");
  await expect(fact("标称基础频率")).toHaveCount(0);
  await expect(fact("标称最高频率")).toHaveCount(0);
});

test("CPU 独立展示可用标称读数和缺报字段", async ({ page }) => {
  await setup(page, volumes, { baseClockMhz: 2400 });
  await page.getByRole("button", { name: "CPU 规格", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "CPU 硬件参数", exact: true });
  const fact = label => dialog.locator(".ccc-fact-row").filter({ has: page.getByText(label, { exact: true }) }).locator("dd");
  await expect(fact("标称基础频率")).toHaveText("2.4 GHz");
  await expect(fact("标称最高频率")).toHaveText("未知");
});

test("当前模式按采样更新插画，空值、未知编码和停采显示中性色", async ({ page }) => {
  await page.clock.install();
  await setup(page);
  const modeCard = overview(page).getByRole("region", { name: "当前模式", exact: true });
  const mode = modeCard.getByRole("status");
  const art = modeCard.locator("svg.ccc-preset-artwork");
  await expect(art).toHaveCount(1);
  await expect(art).toHaveAttribute("aria-hidden", "true");
  await expect(modeCard.getByRole("heading")).toHaveCount(0);
  await expect(modeCard.locator(":scope > .ccc-panel-head")).toHaveCount(0);
  await expect(mode).toHaveText("性能模式");
  await expect(mode).toHaveCSS("background-image", "none");
  await expect(art).toHaveAttribute("data-preset-palette", "performance");
  for (const [value, name, kind] of [[0, "安静模式", "quiet"], [4, "未知", "neutral"], [99, "未知", "neutral"], [null, "未知", "neutral"]]) {
    await page.clock.fastForward(30);
    await publishMode(page, value);
    await expect(mode).toHaveText(name);
    await expect(art).toHaveAttribute("data-preset-palette", kind);
  }
  await page.clock.fastForward(4_000);
  await expect(mode).toHaveText("未知");
  await expect(mode).toHaveCSS("background-image", "none");
  await expect(art).toHaveAttribute("data-preset-palette", "neutral");
  await expect(art).not.toHaveAttribute("data-switching", "true");
  await expect(modeCard.locator(":scope > .ccc-panel-head")).toBeVisible();
  await expect(modeCard.getByText("读数停滞", { exact: true })).toBeVisible();
  await expect(modeCard.getByRole("button", { name: "重试", exact: true })).toBeVisible();
  await expect(modeCard.locator("button, input")).toHaveCount(1);
  expect(await page.evaluate(() => window.__uiFixture.calls.filter(({ command }) =>
    /^(read|apply|restore)_oem_power_mode$/.test(command)))).toEqual([]);
});

async function expectLayeredArtwork(card) {
  const layout = await card.evaluate(section => {
    const scene = section.querySelector(".ccc-preset-scene");
    const frame = scene.getBoundingClientRect();
    const layers = [".ccc-preset-power", ".ccc-preset-current", ".ccc-preset-artwork"].map(selector => scene.querySelector(selector));
    return {
      layers: layers.map(layer => getComputedStyle(layer).zIndex),
      contained: layers.every(layer => {
        const box = layer.getBoundingClientRect();
        return box.left >= frame.left - 1 && box.right <= frame.right + 1 && box.top >= frame.top - 1 && box.bottom <= frame.bottom + 1;
      }),
    };
  });
  expect(layout).toEqual({ layers: ["0", "1", "2"], contained: true });
}

test("当前模式使用叠层布局，回读后入场且短窗保留温度趋势", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await setup(page);
  const card = overview(page).getByRole("region", { name: "当前模式", exact: true });
  const art = card.locator("svg.ccc-preset-artwork");
  await expect(art).toHaveAttribute("data-preset-palette", "performance");
  await expect(page.locator("html")).toHaveAttribute("data-motion", "reduce");
  await page.evaluate(() => { document.documentElement.dataset.motion = "system"; });
  await art.evaluate(svg => {
    const freeze = event => {
      if (event.animationName !== "ccc-preset-reveal") return;
      svg.removeEventListener("animationstart", freeze);
      for (const animation of svg.getAnimations({ subtree: true })) {
        animation.pause();
        animation.currentTime = 220;
      }
    };
    svg.addEventListener("animationstart", freeze);
  });
  await publishMode(page, 3);
  await expect(card.getByRole("status")).toHaveText("娱乐模式");
  await expect(art).toHaveAttribute("data-preset-palette", "entertainment");
  const incoming = art.locator(".ccc-preset-layer:not([data-outgoing])");
  await expect(incoming.locator(".ccc-preset-drawing")).not.toHaveCSS("opacity", "1");
  await expectLayeredArtwork(card);
  expect((await art.boundingBox()).height).toBeGreaterThan(150);
  await card.screenshot({ path: test.info().outputPath("overview-preset-reveal.png") });
  await art.evaluate(svg => { for (const animation of svg.getAnimations({ subtree: true })) animation.play(); });
  await expect(art).not.toHaveAttribute("data-switching", "true");
  await expect(incoming.locator("[data-preset-subject]")).toHaveCSS("animation-name", "ccc-play-prism-lift");

  await page.emulateMedia({ reducedMotion: "reduce" });
  await publishMode(page, 1);
  await expect(art).toHaveAttribute("data-preset-palette", "eco");
  await expect(art).not.toHaveAttribute("data-switching", "true");
  await page.evaluate(() => { document.documentElement.dataset.theme = "dark"; });
  await page.setViewportSize({ width: 900, height: 560 });
  expect((await art.boundingBox()).height).toBeLessThanOrEqual(149);
  for (const part of ["CPU", "GPU"]) {
    const plot = temperature(page, part);
    await plot.evaluate(element => element.scrollIntoView({ block: "center" }));
    await expect(plot).toBeInViewport({ ratio: .99 });
  }
  await page.setViewportSize({ width: 360, height: 800 });
  await expectLayeredArtwork(card);
  await card.screenshot({ path: test.info().outputPath("overview-chip-dark-360.png") });
});

async function expectHardwareHeader(panel, kind) {
  const header = panel.locator(".ccc-hardware-identity");
  await expect(header.locator(`.ccc-hardware-art.is-${kind}`)).toBeVisible();
  await expect(header.locator("img")).toHaveCount(0);
  const layout = await header.evaluate(element => {
    const layers = [".ccc-hardware-watermark", ".ccc-hardware-description", ".ccc-hardware-emblem", ".ccc-hardware-action"]
      .map(selector => element.querySelector(selector));
    const [, title, art, action] = layers.map(layer => layer.getBoundingClientRect());
    return {
      layers: layers.map(layer => getComputedStyle(layer).zIndex),
      leftTitle: title.left < art.left && title.left < action.left,
      fits: element.scrollWidth <= element.clientWidth + 1,
    };
  });
  expect(layout).toEqual({ layers: ["0", "1", "2", "3"], leftTitle: true, fits: true });
}

async function expectDetailsEntry(page, panel, label, title) {
  const info = panel.getByRole("button", { name: label, exact: true });
  await expect(info).toHaveText("");
  await expect(info.locator("svg")).toHaveAttribute("data-icon", "info");
  await info.focus();
  await expect(page.getByRole("tooltip")).toHaveText(title);
  await info.press("Enter");
  await expect(page.getByRole("dialog", { name: title, exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(info).toBeFocused();
}

test("概览卡头、绘图区和读数栏对齐，详情可用键盘打开", async ({ page }) => {
  await setup(page);
  const cpu = sensor(page, "CPU");
  const gpu = sensor(page, "GPU");
  const panels = [[cpu, "CPU 规格", "CPU 硬件参数"], [gpu, "GPU 规格", "GPU 硬件参数"],
    [memory(page), "内存详情", "内存详细信息"], [storage(page), "存储详情", "存储详细信息"]];
  await expect(cpu.getByRole("meter", { name: "CPU 利用率" })).toBeVisible();
  const sampleLayout = () => page.evaluate(async () => {
    const sample = window.__uiHardwareSnapshot();
    window.__uiEmitHardware({ ...sample, oemPowerMode: 3, fan: { ...sample.fan, cpu: { ...sample.fan.cpu, dutyPct: 100 } },
      nvidia: { ...sample.nvidia, name: "NVIDIA GeForce RTX 4060 Laptop GPU", memTotalMb: 8192 } });
  });
  await sampleLayout();
  await expect(gpu.getByText("显存占用", { exact: true })).toHaveCount(0);
  await expect(overview(page).getByText(/^采样 \d{2}:\d{2}:\d{2}$/)).toHaveCount(0);
  for (const [panel, label, title] of panels) await expectDetailsEntry(page, panel, label, title);

  for (const [theme, width] of [["light", 1440], ["dark", 360]]) {
    await page.evaluate(theme => { document.documentElement.dataset.theme = theme; }, theme);
    await page.setViewportSize({ width, height: 900 });
    await expectHardwareHeader(cpu, "cpu");
    await expectHardwareHeader(gpu, "gpu");
    await expectHardwareHeader(memory(page), "memory");
    const storageTitle = storage(page).getByRole("heading", { name: "本地存储", exact: true });
    await expect(storageTitle).toBeVisible();
    await expect(storageTitle.locator("svg, img")).toHaveCount(0);
    const volumeInk = await storage(page).locator(".ccc-storage-info h4").first().evaluate(title => getComputedStyle(title).color);
    await expect(storageTitle).toHaveCSS("color", volumeInk);
    const cardHeadings = await overview(page).locator(".ccc-capacity-card").evaluateAll(cards => cards.map(card => {
      const title = card.querySelector(".ccc-hardware-description h3").getBoundingClientRect();
      const detail = card.querySelector(".ccc-hardware-action button").getBoundingClientRect();
      return [title.left, detail.right, detail.top - title.top];
    }));
    expect(cardHeadings[1]).toEqual(cardHeadings[0]);
    for (const [panel, labels] of [
      [cpu, ["当前温度", "活跃频率", "风扇强度"]],
      [gpu, ["当前温度", "当前频率", "风扇强度"]],
    ]) {
      await expect(panel.locator(".ccc-meter-ring")).toHaveCount(1);
      const readouts = panel.locator(".ccc-overview-metrics");
      await expect(readouts.locator(".ccc-meter-label")).toHaveText(labels);
      await expect(readouts.locator("svg, img")).toHaveCount(0);
      const [header, grid, chart] = await Promise.all([
        panel.locator(".ccc-hardware-identity").boundingBox(),
        readouts.boundingBox(),
        panel.locator(".ccc-trend-chart").boundingBox(),
      ]);
      const trend = panel.locator(".ccc-trend-chart");
      await expect(panel.locator(".ccc-overview-charts")).toHaveCSS("border-top-style", "solid");
      await expect(trend).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
      expect(await trend.locator(".ccc-trend-tick").evaluateAll(ticks => ticks.every(tick => {
        const outer = tick.closest(".ccc-trend-chart").getBoundingClientRect();
        const inner = tick.getBoundingClientRect();
        return inner.right < outer.right && inner.top > outer.top && inner.bottom < outer.bottom;
      }))).toBe(true);
      const cells = await panel.locator(".ccc-meter-compact").evaluateAll(items => items.map(item => ({
        y: item.getBoundingClientRect().top, bottom: item.querySelector("output").getBoundingClientRect().bottom,
        fits: item.scrollWidth <= item.clientWidth + 1,
      })));
      expect(grid.y).toBeGreaterThan(header.y + header.height);
      expect(chart.y).toBeGreaterThan(grid.y + grid.height);
      expect(cells.every(cell => cell.fits)).toBe(true);
      const rows = new Map(cells.map(({ y, bottom }) => [y, bottom]));
      expect(rows.size).toBe(width === 1440 ? 1 : 2);
      expect(cells.every(({ y, bottom }) => Math.abs(rows.get(y) - bottom) < 1)).toBe(true);
      expect(grid.y + grid.height).toBeGreaterThan(Math.max(...cells.map(cell => cell.bottom)));
    }
    if (width === 1440) {
      for (const selector of [".ccc-trend-plot", ".ccc-overview-metrics"]) {
        const [left, right] = await Promise.all([cpu.locator(selector).boundingBox(), gpu.locator(selector).boundingBox()]);
        expect(left.y).toBeCloseTo(right.y, 0);
      }
    }
    const modeCard = overview(page).getByRole("region", { name: "当前模式", exact: true });
    await sampleLayout();
    await expect(modeCard.getByRole("status")).toHaveText("娱乐模式");
    await modeCard.screenshot({ path: `target/ui-check/overview-current-mode-${theme}-${width}.png` });
    await cpu.locator("..").screenshot({ path: `target/ui-check/overview-processor-readouts-${theme}-${width}.png` });
  }
});

test("温度趋势仅标两端，按采样时刻定位并保留缺测断点", async ({ page }) => {
  await setup(page);
  const latestCpu = sensor(page, "CPU").getByLabel("CPU 当前温度");
  const latestGpu = sensor(page, "GPU").getByLabel("GPU 当前温度");
  const cpuPlot = temperature(page, "CPU"), gpuPlot = temperature(page, "GPU");
  const cpuLine = cpuPlot.locator(".ccc-trend-line"), gpuLine = gpuPlot.locator(".ccc-trend-line");
  await expect(latestCpu).toHaveText("50 °C");
  for (const [part, palette] of [["CPU", "overview-cpu"], ["GPU", "overview-gpu"]]) {
    await expectSeriesGradient(sensor(page, part).locator(".ccc-overview-utilization .ccc-meter-ring-fill"), "stroke", palette);
  }
  await expect(cpuPlot.locator(".ccc-trend-marker")).toHaveCount(1);
  await expect(cpuPlot.locator(".ccc-trend-area")).toHaveCount(0);
  await page.evaluate(() => {
    const sample = window.__uiHardwareSnapshot();
    window.__uiEmitHardware({ ...sample, sampledAtMs: sample.sampledAtMs + 100,
      fan: { ...sample.fan, cpu: { ...sample.fan.cpu, tempC: 95 } } });
  });
  await expect(latestCpu).toHaveText("95 °C");
  await expect(latestCpu).toHaveAttribute("data-alert", "true");
  await page.evaluate(async () => {
    const sample = window.__uiHardwareSnapshot();
    const start = sample.sampledAtMs + 301_000;
    window.__overviewSnapshot = { ...sample, sampledAtMs: start };
    for (const [offset, cpu, gpu] of [[0, 45, 49], [500, 0, null], [1500, null, 54], [2500, 60.5, 55],
      [11500, 98, 87], [12500, 95, 88], [13500, 94.8, 89]]) {
      window.__uiEmitHardware({
        ...sample, sampledAtMs: start + offset, fan: { ...sample.fan, cpu: { ...sample.fan.cpu, tempC: cpu } },
        nvidia: { ...sample.nvidia, tempC: gpu },
      });
    }
  });
  await expect(latestCpu).toHaveText("94.8 °C");
  await expect(latestCpu).not.toHaveAttribute("data-alert");
  await expect(latestGpu).toHaveText("89 °C");
  for (const part of ["CPU", "GPU"]) {
    const card = sensor(page, part);
    await expect(card.locator(".ccc-trend-peak")).toHaveCount(0);
    await expect(card.getByText(/^(5 分钟最高|5 分钟前|现在)$/)).toHaveCount(0);
  }
  for (const plot of [cpuPlot, gpuPlot]) {
    await expect(plot.locator(".ccc-trend-tick")).toHaveText(["110°", "20°"]);
    await expect(plot.locator(".ccc-trend-grid")).toHaveCount(2);
    await expect(plot.locator(".ccc-temperature-limit, .ccc-temperature-zone, [data-hot]")).toHaveCount(0);
  }
  await expect(cpuLine).toHaveAttribute("d", /^M95\.500 [\d.]+ L95\.667 100\.000 M96\.333 [\d.]+ M99\.333 [\d.]+ L99\.667 [\d.]+ L100\.000 [\d.]+$/);
  await expect(gpuLine).toHaveAttribute("d", /^M95\.500 [\d.]+ M96\.000 [\d.]+ L96\.333 [\d.]+ M99\.333 [\d.]+ L99\.667 [\d.]+ L100\.000 [\d.]+$/);
  await expect(cpuPlot.locator(".ccc-trend-area")).toHaveAttribute("d", /L95\.667 100 L95\.500 100 Z M99\.333 .*L100\.000 100 L99\.333 100 Z$/);
  await expect(cpuPlot.locator(".ccc-trend-area")).toHaveAttribute("fill", /^url\(#/);
  for (const [card, palette] of [[sensor(page, "CPU"), "overview-cpu"], [sensor(page, "GPU"), "overview-gpu"]]) {
    const trend = card.locator(".ccc-trend-lines");
    const line = trend.locator(".ccc-trend-line");
    await expectSeriesGradient(line, "stroke", palette);
    const strokeId = (await line.getAttribute("stroke")).slice(5, -1);
    await expect(trend.locator(`linearGradient[id="${strokeId}"]`)).toHaveAttribute("gradientUnits", "userSpaceOnUse");
  }
  const plot = cpuPlot.locator(".ccc-trend-plot");
  const { width, height } = await plot.boundingBox();
  await plot.hover({ position: { x: width * .99333, y: height / 2 } });
  await expect(cpuPlot.locator(".ccc-trend-tooltip")).toContainText("98 °C");
  await expect(cpuPlot.locator(".ccc-trend-cursor")).toHaveAttribute("d", "M99.333 0V100");
  await plot.hover({ position: { x: width * .97833, y: height / 2 } });
  await expect(cpuPlot.locator(".ccc-trend-tooltip")).toHaveCount(0);
  await page.evaluate(() => {
    const sample = window.__overviewSnapshot;
    window.__uiEmitHardware({
      ...sample, sampledAtMs: sample.sampledAtMs + 14500, fan: { ...sample.fan, cpu: { ...sample.fan.cpu, tempC: null } },
      nvidia: null, nvidiaSuspended: true,
    });
  });
  await expect(latestCpu).toHaveText("—");
  await expect(latestGpu).toHaveText("—");
  const missingGpu = sensor(page, "GPU").getByRole("img", { name: "GPU 利用率：暂无读数", exact: true });
  await expect(missingGpu.locator("output")).toHaveText("—");
  await expect(missingGpu.locator(".ccc-meter-ring-fill")).toHaveCount(0);
  await expect(cpuLine).toHaveAttribute("d", /L99\.667 [\d.]+$/);
  await expect(gpuLine).toHaveAttribute("d", /L99\.667 [\d.]+$/);
  await expectHardwareHeader(sensor(page, "GPU"), "gpu");
});

test("磁盘卷、详情和显存总量沿用真实容量与统一单位", async ({ page }) => {
  await setup(page);
  const disks = storage(page);
  await expect(disks.getByRole("listitem")).toHaveCount(6);
  await expect(disks.getByRole("heading", { name: "系统 (C:)", exact: true })).toBeVisible();
  await expect(disks.getByRole("heading", { name: "本地磁盘 (E:)", exact: true })).toBeVisible();
  await expect(disks.getByText("213 GB 可用 · 共 460 GB", { exact: true })).toBeVisible();
  await expect(disks.getByText("852 MB 可用 · 共 922 MB", { exact: true })).toBeVisible();
  await expect(disks.getByText("2 KB 可用 · 共 4 KB", { exact: true })).toBeVisible();
  const meter = mount => disks.getByRole("meter", { name: `${mount} 使用量`, exact: true });
  const cUsage = meter("C:");
  await expect(cUsage).toHaveAttribute("aria-valuemax", "100");
  expect(Number(await cUsage.getAttribute("aria-valuenow"))).toBeCloseTo(247 / 460 * 100, 6);
  await expect(cUsage.locator("output")).toHaveText("54 %");
  await expect(cUsage.locator(".ccc-meter-ring-track")).toHaveAttribute("d", /Z$/);
  const fill = cUsage.locator(".ccc-meter-ring-fill");
  await expect(fill).toHaveAttribute("pathLength", "100");
  expect(parseFloat(await fill.getAttribute("stroke-dasharray"))).toBeCloseTo(247 / 460 * 100, 6);
  await expect(meter("E:").locator("output")).toHaveText("0 %");
  await expect(meter("E:").locator(".ccc-meter-ring-fill")).toHaveCount(0);
  await expect(disks.getByText("1 TB 可用 · 共 1 TB", { exact: true })).toBeVisible();
  await expect(meter("R:")).toHaveCount(0);
  await expect(disks.getByText("容量未知", { exact: true })).toBeVisible();
  await expect(memory(page).getByLabel("内存已用容量")).toHaveText("8 GB");
  await expect(overview(page)).not.toContainText(/(?:Ki|Mi|Gi|Ti)B\b/);
  await disks.getByRole("button", { name: "存储详情", exact: true }).click();
  const detail = page.getByRole("dialog", { name: "存储详细信息", exact: true });
  await expect(detail.getByText("247 GB", { exact: true })).toBeVisible();
  await expect(detail.getByText("852 MB", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "GPU 规格", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "GPU 硬件参数" }).getByText("7.81 GB", { exact: true })).toBeVisible();
});

test("磁盘卷的容量环与百分比在深浅主题按占用比例分六档着色", async ({ page }) => {
  await setup(page, [
    volume("A:", null, 1000 * GB, 1000 * GB), volume("L:", null, 1000 * GB, 810 * GB),
    volume("B:", null, 1000 * GB, 800 * GB), volume("C:", null, 1000 * GB, 610 * GB),
    volume("D:", null, 1000 * GB, 600 * GB), volume("E:", null, 1000 * GB, 410 * GB),
    volume("F:", null, 1000 * GB, 400 * GB), volume("G:", null, 1000 * GB, 210 * GB),
    volume("W:", null, 1000 * GB, 204 * GB), volume("X:", null, 1000 * GB, 106 * GB),
    volume("Y:", null, 1000 * GB, 104 * GB),
    volume("Z:", "已满", 1000 * GB, 0), volume("R:", "离线卷", 0, 0),
  ]);
  const disks = storage(page);
  const artwork = disks.locator(".ccc-hardware-art.is-storage");
  await expect(artwork.locator("[data-m2-drive]")).toHaveCount(13);
  await expect(artwork.locator("linearGradient, radialGradient, filter, [fill^='url('], [stroke^='url(']")).toHaveCount(0);
  const item = mount => disks.locator("li").filter({ hasText: `(${mount})` });
  const colors = (mount, level) => item(mount).evaluate((el, level) => {
    const probe = document.createElement("span");
    el.append(probe);
    const color = expression => { probe.style.color = expression; return getComputedStyle(probe).color; };
    const fill = el.querySelector(".ccc-meter-ring-fill");
    const track = getComputedStyle(el.querySelector(".ccc-meter-ring-track"));
    const percent = getComputedStyle(el.querySelector(".ccc-meter-value"));
    const value = {
      percent: percent.color, weight: percent.fontWeight,
      fill: fill ? getComputedStyle(fill).stroke : null,
      track: track.stroke,
      expected: color(`var(--ccc-storage-usage-${level})`),
      expectedTrack: color(`color-mix(in srgb, var(--ccc-storage-usage-${level}) 26%, var(--ccc-content-muted))`),
      caption: getComputedStyle(el.querySelector(".ccc-storage-info > .ccc-capacity-available")).color,
      label: color("var(--ccc-chart-label)"),
    };
    probe.remove();
    return value;
  }, level);
  const bands = [
    ["A:", 0, "low"], ["L:", 19, "low"],
    ["B:", 20, "normal"], ["C:", 39, "normal"],
    ["D:", 40, "moderate"], ["E:", 59, "moderate"],
    ["F:", 60, "elevated"], ["G:", 79, "elevated"],
    ["W:", 80, "warning"], ["X:", 89, "warning"],
    ["Y:", 90, "critical"], ["Z:", 100, "critical"],
  ];
  for (const theme of ["light", "dark"]) {
    await page.evaluate(theme => { document.documentElement.dataset.theme = theme; }, theme);
    for (const [mount, percent, level] of bands) {
      await expect(item(mount).locator("output")).toHaveText(`${percent} %`);
      await expect(item(mount)).toHaveAttribute("data-usage", level);
      const actual = await colors(mount, level);
      expect(actual.percent).toBe(actual.expected);
      expect(actual.fill).toBe(percent === 0 ? null : actual.expected);
      expect(actual.track).toBe(actual.expectedTrack);
      expect(actual.caption).toBe(actual.label);
      expect(actual.weight).toBe(level === "critical" ? "700" : "600");
    }
    await disks.screenshot({ path: test.info().outputPath(`storage-${theme}.png`) });
  }
  await expect(item("Z:").locator(".ccc-meter-ring-fill")).toHaveAttribute("stroke-dasharray", "100 100");
  await expect(item("R:")).not.toHaveAttribute("data-usage", /.+/);
  await expect(item("R:").getByRole("meter")).toHaveCount(0);
  await disks.getByRole("button", { name: "存储详情", exact: true }).click();
  const detail = page.getByRole("dialog", { name: "存储详细信息", exact: true });
  await expect(detail.getByText("容量环显示已用比例，并按占用比例分档配色。用到 80% 起提醒留意，90% 起建议清理空间。")).toBeVisible();
});

test("多磁盘时内存与存储上下排列，磁盘卷随宽度排布", async ({ page }) => {
  await page.clock.install();
  await setup(page);
  await expect(storage(page).getByRole("listitem")).toHaveCount(6);
  await sampleMemory(page, 6 * GB);
  await expect(memory(page).getByRole("meter", { name: "当前内存使用率" })).toHaveAttribute("aria-valuenow", "62.5");
  await page.evaluate(async () => {
    const sample = window.__uiHardwareSnapshot();
    for (let index = 1; index <= 300; index++) {
      if (index >= 122 && index <= 137) continue;
      const cpuTemp = Math.round(48 + Math.min(index, 210) * 0.238 + Math.sin(index / 6) * 2);
      const tempC = index >= 235 && index <= 248 ? null : Math.round(44 + Math.min(index, 200) * 0.218 + Math.sin(index / 8) * 1.5);
      window.__uiEmitHardware({ ...sample, sampledAtMs: sample.sampledAtMs + index * 1000,
        fan: { ...sample.fan, cpu: { ...sample.fan.cpu, tempC: cpuTemp } }, nvidia: { ...sample.nvidia, tempC } });
    }
  });
  await expect(sensor(page, "CPU").getByLabel("CPU 当前温度")).toHaveAttribute("data-alert", "true");
  for (const theme of ["light", "dark"]) {
    await page.evaluate(theme => { document.documentElement.dataset.theme = theme; }, theme);
    for (const width of [360, 900, 1440]) {
      await page.setViewportSize({ width, height: 900 });
      const [ram, disk] = await overview(page).evaluate(root => ["系统内存概览", "本地存储概览"].map(label => {
        const card = root.querySelector(`section[aria-label="${label}"]`);
        const { x, y, width, height } = card.getBoundingClientRect();
        return { x, y, width, height };
      }));
      expect(disk.y).toBeGreaterThan(ram.y + ram.height);
      expect(disk.x).toBeCloseTo(ram.x, 0);
      expect(disk.width).toBeCloseTo(ram.width, 0);
      const cells = await storage(page).getByRole("listitem").evaluateAll(items => items.map(item => {
        const right = item.getBoundingClientRect().right;
        const info = item.querySelector(".ccc-storage-info");
        const mount = item.querySelector("h4 > :last-child");
        return { x: item.offsetLeft, right, fits: info.scrollWidth <= info.clientWidth + 1 && mount.getBoundingClientRect().right <= right + 1 };
      }));
      const columns = new Set(cells.map(item => item.x)).size;
      if (width === 360) expect(columns).toBe(1);
      else expect(columns).toBeGreaterThanOrEqual(width === 1440 ? 3 : 2);
      expect(cells.every(item => item.right <= width && item.fits)).toBe(true);
      for (const part of ["CPU", "GPU"]) {
        const plot = temperature(page, part);
        await expect(plot).toBeVisible();
        const chartFits = await plot.evaluate(element => {
          const card = element.closest("section");
          const frame = card.getBoundingClientRect();
          return card.scrollWidth <= card.clientWidth + 1 &&
            [element, ...element.querySelectorAll(".ccc-trend-marker")].every(item => {
              const bounds = item.getBoundingClientRect();
              return bounds.left >= frame.left && bounds.right <= frame.right;
            });
        });
        expect(chartFits).toBe(true);
        if (width === 360 || width === 1440) {
          await plot.screenshot({ path: test.info().outputPath(`overview-temperature-${part}-${theme}-${width}.png`) });
        }
      }
      if (width === 1440) {
        await sensor(page, "CPU").locator("..").screenshot({ path: test.info().outputPath(`overview-processor-trends-${theme}.png`) });
        await memory(page).locator("..").screenshot({ path: test.info().outputPath(`overview-capacity-${theme}.png`) });
      }
    }
  }
  const repeatWrites = await page.evaluate(() => window.__uiFixture.calls.filter(({ command }) => /^(apply_|restore_|save_)/.test(command)));
  expect(repeatWrites).toEqual([]);
});
