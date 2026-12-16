import { openProfileResults, openProfileSave, openStartupParameters, profilePanel, saveProfileButton, showProfileMenu, showProfileSettings } from "./profile-review.mjs";
import { configurationView, previewConfiguration } from "./configuration-review.mjs";
import { openWorkspace, openPowerArea, openPowerProfileEditor } from "./workspace.mjs";
import { test, expect } from "@playwright/test";
import { readFile } from "node:fs/promises";
import { MOCK_IPC } from "./mock-ipc.mjs";

const panel = page => page.getByRole("region", { name: "档案预览", exact: true });
const card = dialog => dialog.getByRole("region", { name: "档案按键映射与宏", exact: true });
const writes = page => page.evaluate(() => window.__uiFixture.calls.filter(c => /^(apply_|save_|import_|set_startup)/.test(c.command)));

async function select(page) {
  await openPowerArea(page, "配置档案");
  await page.getByRole("region", { name: "档案列表" }).getByRole("button", { name: /隔离档案/ }).click();
  await showProfileSettings(page);
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.addInitScript(() => {
    const data = window.__uiFixture;
    const configuration = { devices: [
      { device: "keyboard", enabled: true, bindings: [{ trigger: 30, action: { kind: "disable" } }, { trigger: 31, action: { kind: "keys", steps: [
        { kind: "key", scanCode: 32, pressed: true, delayAfterMs: 20 }, { kind: "key", scanCode: 32, pressed: false, delayAfterMs: 40 }] } }] },
      { device: "mouse", enabled: false, bindings: [{ trigger: 1, action: { kind: "text", text: "隔离宏内容", before: [], after: [] } },
        { trigger: 64, action: { kind: "launch", path: "F:\\isolated\\helper.exe" } }] },
    ] };
    data.profile.settings.keymap = { configuration: structuredClone(configuration) };
    data.keymap = { revision: "keymap-0", configuration, runtime: { running: true, error: null } };
  });
  await page.goto("/");
  await openWorkspace(page, "键盘与灯光");
});

test("档案预览只读并在确认后应用完整映射配置", async ({ page }) => {
  await select(page);
  await previewConfiguration(page);
  const keymap = card(panel(page));
  await expect(keymap).toContainText("用户态映射引擎");
  await expect(keymap.getByRole("img", { name: "键盘映射范围" })).toBeVisible();
  await expect(keymap.getByRole("button")).toHaveCount(0);
  await expect(keymap.locator("input")).toHaveCount(0);
  expect(await writes(page)).toEqual([]);
  await configurationView(page).getByRole("button", { name: "应用档案", exact: true }).click();
  const calls = await writes(page);
  expect(calls).toHaveLength(1);
  expect(calls[0].args.expected.settings.keymap.configuration.devices).toHaveLength(2);
  const results = await openProfileResults(page);
  await expect(results).toContainText("提交按键映射与宏");
});

test("捕获保存完整键盘与鼠标配置及各自启用状态", async ({ page }) => {
  await select(page);
  await openProfileSave(page, "映射档案", ["设备功能"]);
  await saveProfileButton(page).click();
  const download = page.waitForEvent("download");
  await (await showProfileMenu(page)).getByRole("button", { name: "导出档案", exact: true }).click();
  const file = JSON.parse(await readFile(await (await download).path(), "utf8"));
  expect(file.settings.keymap.configuration.devices).toHaveLength(2);
  expect(file.settings.keymap.configuration.devices[0]).toMatchObject({ device: "keyboard", enabled: true });
  expect(file.settings.keymap.configuration.devices[1]).toMatchObject({ device: "mouse", enabled: false });
  expect((await writes(page)).map(c => c.command)).toEqual(["save_profile"]);
});

test("导入映射仅在预览时展示引擎语义，不提前运行动作", async ({ page }) => {
  await select(page);
  const file = await page.evaluate(() => {
    const file = structuredClone(window.__uiFixture.profile);
    file.name = "程序宏";
    file.settings.keymap.configuration.devices[1].enabled = true;
    return file;
  });
  await page.getByLabel("导入配置档案", { exact: true }).setInputFiles({
    name: "程序宏.json",
    mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(file)),
  });
  await showProfileSettings(page);
  await expect(card(profilePanel(page))).toContainText("用户态映射引擎");
  expect(await writes(page)).toEqual([]);
});

test("启动档案共享完整映射目标且不提前执行", async ({ page }) => {
  await openPowerProfileEditor(page);
  const startup = page.getByRole("region", { name: "启动档案", exact: true });
  await startup.getByRole("combobox", { name: "启动档案", exact: true }).click();
  await page.getByRole("option", { name: "隔离档案", exact: true }).click();
  const parameters = await openStartupParameters(page);
  await expect(parameters.getByLabel("档案按键映射与宏")).toContainText("用户态映射引擎");
  await page.keyboard.press("Escape");
  await configurationView(page).getByRole("button", { name: "授权启动应用档案", exact: true }).click();
  const calls = await writes(page);
  expect(calls.map(c => c.command)).toEqual(["set_startup_profile"]);
  expect(calls[0].args.expected.settings.keymap.configuration.devices).toHaveLength(2);
});

test("映射卡片宽窄深浅布局保持模块边框且不溢出", async ({ page }) => {
  await select(page);
  await previewConfiguration(page);
  const keymap = card(profilePanel(page));
  for (const theme of ["light", "dark"]) {
    await page.evaluate(theme => { document.documentElement.dataset.theme = theme; }, theme);
    for (const width of [360, 760, 1440]) {
      await page.setViewportSize({ width, height: 960 });
      await keymap.scrollIntoViewIfNeeded();
      expect(await keymap.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
      await expect(keymap).toHaveAttribute("data-surface", "group");
    }
  }
  expect(await page.evaluate(() => window.__uiFixture.faults)).toEqual([]);
});
