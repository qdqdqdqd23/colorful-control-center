import { expect, test } from "@playwright/test";
import { MOCK_IPC } from "./mock-ipc.mjs";
import { openWorkspace } from "./workspace.mjs";

const signal = (page, active) => page.evaluate(value => window.__uiEmit("window-activity", value), active);
const count = (page, command) => page.evaluate(name =>
  window.__uiFixture.calls.filter(call => call.command === name).length, command);

test.beforeEach(async ({ page }) => {
  await page.clock.install();
  await page.addInitScript({ content: MOCK_IPC });
});

test("首开接收等待中的托盘导航，隐藏暂停初始化，恢复后定位散热", async ({ page }) => {
  await page.addInitScript(() => {
    window.__uiFixture.preparation = { stage: "hardware" };
    const ipc = window.__TAURI_INTERNALS__, invoke = ipc.invoke;
    ipc.invoke = async (command, args) => {
      if (command === "window_ready") {
        window.__uiEmit("window-activity", false);
        window.__uiEmit("tray-navigation-request", { kind: "cooling" });
      }
      return invoke(command, args);
    };
  });
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-window-active", "false");
  const reads = await count(page, "read_application_preparation");
  await page.evaluate(() => { window.__uiFixture.preparation.stage = "ready"; });
  await page.clock.fastForward(2100);
  expect(await count(page, "read_application_preparation")).toBe(reads);
  await signal(page, true);
  await expect(page.getByRole("main", { name: "性能与散热" })).toBeVisible();
  await expect(page.locator(".ccc-fan-speed")).toBeVisible();
  expect(await count(page, "window_ready")).toBe(1);
});

test("原生最小化与文档隐藏各自阻止轮询，失焦仍采样，恢复不重复订阅", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator(".ccc-preset-artwork")).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  const before = await count(page, "read_profile_application");
  await page.clock.fastForward(1000);
  expect(await count(page, "read_profile_application")).toBeGreaterThan(before);
  await signal(page, false);
  await expect(page.locator(".ccc-preset-artwork, .ccc-trend-chart")).toHaveCount(0);
  const commands = ["read_profile_application", "read_automatic_display_trial", "read_system_inventory"];
  const counts = () => Promise.all(commands.map(command => count(page, command)));
  const paused = await counts();
  await page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value: "hidden" });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await signal(page, true);
  await page.clock.fastForward(31000);
  expect(await counts()).toEqual(paused);
  await page.evaluate(() => {
    delete document.visibilityState;
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await signal(page, true);
  await expect(page.locator(".ccc-preset-artwork")).toBeVisible();
  await expect.poll(counts).toEqual(paused.map(value => value + 1));
  expect(await page.evaluate(() => window.__uiFixture.calls
    .filter(call => call.command === "update_hardware_monitoring").map(call => call.args.active)))
    .toEqual([true, false, true]);
});

test("隐藏期间硬件变更不触发调校回读，恢复时读取一次", async ({ page }) => {
  await page.goto("/");
  await openWorkspace(page, "性能与散热");
  await expect(page.locator(".ccc-fan-speed")).toBeVisible();
  const counts = () => Promise.all(["read_power_profile", "read_gpu_profile"].map(command => count(page, command)));
  await signal(page, false);
  await expect(page.locator(".ccc-fan-speed")).toHaveCount(0);
  const paused = await counts();
  await page.evaluate(() => window.__uiEmit("hardware-controls-changed", null));
  await page.clock.fastForward(5000);
  expect(await counts()).toEqual(paused);
  await signal(page, true);
  await expect.poll(counts).toEqual(paused.map(value => value + 1));
});

test("切页释放大型图形，隐藏时保留灯光编辑对话框和草稿", async ({ page }) => {
  await page.goto("/");
  await openWorkspace(page, "性能与散热");
  await expect(page.locator(".ccc-fan-speed")).toBeVisible();
  await expect(page.locator(".ccc-page[hidden] .ccc-preset-artwork")).toHaveCount(0);
  await openWorkspace(page, "键盘与灯光");
  await expect(page.locator(".ccc-lighting-board-keys")).toBeVisible();
  await expect(page.locator(".ccc-preset-artwork, .ccc-fan-speed")).toHaveCount(0);
  await page.getByRole("button", { name: "配置灯光参数", exact: true }).click();
  const minutes = page.getByRole("spinbutton", { name: "闲置等待分钟" });
  await minutes.fill("1");
  await signal(page, false);
  await expect(page.locator(".ccc-lighting-board-keys")).toHaveCount(0);
  const reads = await count(page, "read_lighting_options");
  await page.clock.fastForward(11000);
  expect(await count(page, "read_lighting_options")).toBe(reads);
  await signal(page, true);
  await expect.poll(() => count(page, "read_lighting_options")).toBe(reads + 1);
  await expect(minutes).toHaveValue("1");
  await page.getByRole("button", { name: "完成编辑" }).click();
  await openWorkspace(page, "概览");
  await expect(page.locator(".ccc-lighting-board-keys")).toHaveCount(0);
  await openWorkspace(page, "键盘与灯光");
  await page.getByRole("button", { name: "配置灯光参数", exact: true }).click();
  await expect(minutes).toHaveValue("1");
  expect(await count(page, "apply_lighting_options")).toBe(0);
});
