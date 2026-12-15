import { expect, test } from "@playwright/test";
import { MOCK_IPC } from "./mock-ipc.mjs";
import { profilePanel } from "./profile-review.mjs";
import { expectSeriesGradient } from "./series-gradient.mjs";
import { openPowerArea } from "./workspace.mjs";

const openProfiles = page => openPowerArea(page, "配置档案");
const personalPreview = page => page.getByRole("region", { name: "档案列表", exact: true })
  .getByRole("region", { name: "档案预览", exact: true });
const savedSettings = page => page.evaluate(() => window.__uiFixture.calls.find(call => call.command === "save_profile").args.args);
const saveButton = page => page.getByRole("button", { name: "保存当前配置", exact: true });
const fileInput = page => page.getByLabel("导入配置档案", { exact: true });
const mutations = page => page.evaluate(() => window.__uiFixture.calls
  .filter(call => /^(apply_profile|apply_builtin_profile|save_profile|delete_profile)$/.test(call.command)).map(call => call.command));

test.beforeEach(async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
});

test("空库展示内置档案，保存性能组不受其他设备失败影响", async ({ page }, testInfo) => {
  await page.evaluate(() => {
    const data = window.__uiFixture;
    data.profile = null;
    data.calibration.recoveryRequired = true;
    data.keyboard.current.effect = null;
    data.fan.currentMode = 6;
  });
  await openProfiles(page);
  await expect(page.getByRole("region", { name: "档案列表", exact: true })).toContainText("还没有个人档案");
  await expect(page.getByRole("region", { name: "内置档案", exact: true }).getByRole("button")).toHaveCount(3);
  await expect(profilePanel(page)).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath("profiles-empty.png") });
  await saveButton(page).click();
  const editor = page.getByRole("dialog", { name: "保存当前配置" });
  await expect(editor.getByRole("checkbox", { name: "性能与散热" })).toBeChecked();
  await expect(editor.getByRole("checkbox", { name: "显示与显卡" })).not.toBeChecked();
  await editor.getByRole("textbox", { name: "档案名" }).fill("夜间静音");
  await expect(editor.locator("dl[aria-label='已读取的配置']")).toHaveAttribute("data-layout", "inline");
  await expect(editor.getByRole("button", { name: "查看已读取的参数" })).toBeVisible();
  await page.screenshot({ path: testInfo.outputPath("profiles-capture.png") });
  await editor.getByRole("button", { name: "保存档案", exact: true }).click();
  await expect(personalPreview(page).getByRole("heading", { name: "夜间静音" })).toBeVisible();
  expect(await savedSettings(page)).toMatchObject({ expectedRevision: null,
    settings: { pl1W: 65, display: null, batteryCharge: null, keyboardLighting: null, lanPolicy: null } });
  await page.evaluate(() => {
    window.__uiFixture.power.pl1W = 45;
    window.__uiFixture.fan.fans[0].t2 = 55;
    window.__uiFixture.fan.fans[0].t4 = 99;
  });
  await page.getByRole("region", { name: "档案列表" }).getByRole("button", { name: /夜间静音/ }).click();
  const row = profilePanel(page).locator("dl[aria-label='档案设置差异'] > div").filter({ hasText: "持续功耗上限 · 保存值" });
  await expect(row).toContainText("45 W");
  await expect(row).toContainText("65 W");
  const curve = profilePanel(page).getByRole("img", { name: "CPU 当前与档案曲线" });
  await expect(curve.locator("..").locator("figcaption")).toContainText("风扇强度 · 终点 99 → 100°C");
  await expect(curve.locator(".ccc-profile-curve-current")).toBeVisible();
  await expectSeriesGradient(curve.locator(".ccc-profile-curve-target"), "stroke", "profile-fan-cpu");
  const details = profilePanel(page).getByRole("button", { name: "查看全部设置" });
  await expect(details).toHaveAttribute("aria-expanded", "false");
  await details.click();
  const cpuValue = profilePanel(page).getByLabel("保存设置 · CPU 持续功耗上限", { exact: true });
  await expect(cpuValue).toHaveText("65 W");
  await profilePanel(page).getByRole("tab", { name: "应用前已读取" }).click();
  await expect(cpuValue).toHaveText("45 W");
  await details.click();
  await page.setViewportSize({ width: 360, height: 720 });
  await page.evaluate(() => { document.documentElement.dataset.theme = "dark"; });
  await page.screenshot({ path: testInfo.outputPath("profiles-preview-dark-narrow.png") });
  expect(await mutations(page)).toEqual(["save_profile"]);
  await profilePanel(page).getByRole("button", { name: "应用档案" }).click();
  await expect(profilePanel(page).getByRole("region", { name: "最近应用记录" })).toContainText("已应用");
  expect(await mutations(page)).toEqual(["save_profile", "apply_profile"]);
});

test("覆盖提示关联规则并允许在电源页重新确认同一个档案", async ({ page }) => {
  await page.evaluate(async () => {
    const { profile } = window.__uiFixture;
    const ipc = window.__TAURI_INTERNALS__;
    await ipc.invoke("set_startup_profile", { expected: profile, expectedMode: null });
    const policy = await ipc.invoke("read_power_profile_policy");
    await ipc.invoke("save_power_profile_policy", { request: { expected: policy.record, enabled: false,
      battery: { file: profile, mode: null }, ac: null, resume: null } });
  });
  await openProfiles(page);
  const profile = profilePanel(page);
  await expect(profile.getByRole("button", { name: "查看电源规则" })).toBeVisible();
  await profile.getByRole("button", { name: "更多" }).click();
  await profile.getByRole("button", { name: "用当前配置更新" }).click();
  const editor = page.getByRole("dialog", { name: "用当前配置更新档案" });
  await expect(editor).toContainText("启动时、使用电池时");
  await expect(editor).toContainText("覆盖后，请到电源页重新确认这些规则");
  await editor.getByRole("button", { name: "覆盖档案" }).click();
  await expect(profile).toContainText("档案有更新，请重新确认关联规则");
  const args = await savedSettings(page);
  expect(args.expectedRevision).toMatch(/^[a-f0-9]{64}$/);
  await profile.getByRole("button", { name: "查看电源规则" }).click();
  await expect(page.getByRole("main", { name: "电源与档案", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "配置档案规则", exact: true }).click();
  const rules = page.getByRole("dialog", { name: "配置档案规则", exact: true });
  const staleRule = rules.getByText("档案有更新，请核对并保存规则");
  await expect(staleRule).toBeVisible();
  await rules.getByRole("button", { name: "保存自动档案规则", exact: true }).click();
  await expect(staleRule).toHaveCount(0);
  await expect(rules.getByRole("button", { name: "授权启动应用档案", exact: true })).toBeEnabled();
});

test("无效风扇档案不阻断其他档案，导入旧字段不产生写入", async ({ page }) => {
  await page.evaluate(() => { window.__uiFixture.rejectedProfiles = ["旧风扇.json"]; });
  await openProfiles(page);
  const list = page.getByRole("region", { name: "档案列表", exact: true });
  await expect(list).toContainText("档案格式不受支持，已保留原文件，请换名重新保存：旧风扇.json");
  await expect(list.getByRole("button", { name: "重新读取档案", exact: true })).toHaveCount(0);
  await expect(personalPreview(page).getByRole("heading", { name: "隔离档案", exact: true })).toBeVisible();
  for (const key of ["dustSchedule", "fanSoftwareCurves"]) {
    const file = { version: 1, name: "旧风扇", savedAtMs: 1, settings: { fanMode: 0, [key]: null } };
    await fileInput(page).setInputFiles({ name: "invalid.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(file)) });
    await expect(page.getByText(/档案文件无效或没有设置/).first()).toBeVisible();
  }
  expect(await mutations(page)).toEqual([]);
});

test("灯光档案导入预览和保存只包含现有设置，删除须确认所见版本", async ({ page }) => {
  await page.evaluate(() => { window.__uiFixture.profile = null; });
  await openProfiles(page);
  const remaining = { idleTimer: { enabled: true, seconds: 45 }, logo: null, bootOverride: false, topCover: null };
  const file = { version: 1, name: "测试导入", savedAtMs: 1, settings: { pl1W: 50,
    lightingOptions: { keyboardType: 6, values: { ...remaining, lightBar: { enabled: true, color: { r: 4, g: 8, b: 12 } } } } } };
  const input = { name: "fixture.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(file)) };
  await fileInput(page).setInputFiles(input);
  const preview = personalPreview(page);
  await expect(preview.getByRole("heading", { name: "测试导入" })).toBeFocused();
  await expect(preview.getByText("待导入", { exact: true })).toBeVisible();
  const targets = preview.locator("dl[aria-label='档案目标值']");
  await expect(targets).toHaveAttribute("data-layout", "rows");
  await expect(targets).toContainText("50 W");
  await expect(preview).not.toContainText("除尘");
  await expect(targets.getByRole("group", { name: "当前值" })).toHaveCount(0);
  expect(await mutations(page)).toEqual([]);
  await preview.getByRole("button", { name: "取消导入", exact: true }).click();
  await expect(preview).toHaveCount(0);
  await expect(page.getByRole("button", { name: "导入档案", exact: true })).toBeFocused();
  await fileInput(page).setInputFiles(input);
  await preview.getByRole("button", { name: "确认导入", exact: true }).click();
  await expect(preview.getByRole("button", { name: "应用档案", exact: true })).toBeVisible();
  expect(await mutations(page)).toEqual(["save_profile"]);
  const saved = (await savedSettings(page)).settings;
  expect(saved).not.toHaveProperty("dustSchedule");
  expect(saved.lightingOptions).toEqual({ keyboardType: 6, values: remaining });
  await preview.getByRole("button", { name: "更多", exact: true }).click();
  await preview.getByRole("button", { name: "删除档案", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: "删除档案", exact: true });
  await expect(confirm).toContainText("删除「测试导入」？");
  await confirm.getByRole("button", { name: "删除档案", exact: true }).click();
  await expect(page.getByRole("region", { name: "档案列表", exact: true })).toContainText("还没有个人档案");
  await expect(preview).toHaveCount(0);
  expect(await mutations(page)).toEqual(["save_profile", "delete_profile"]);
});

test("档案加载失败显示重试入口", async ({ page }) => {
  await page.evaluate(() => { window.__uiFixture.profileListFault = "隔离目录读取失败"; });
  await openProfiles(page);
  await expect(page.getByRole("alert")).toContainText("隔离目录读取失败");
  await expect(page.getByText("还没有个人档案", { exact: true })).toHaveCount(0);
  await page.evaluate(() => { window.__uiFixture.profileListFault = null; });
  await page.getByRole("button", { name: "重新读取档案" }).click();
  await expect(profilePanel(page).getByRole("heading", { name: "隔离档案" })).toBeVisible();
});
