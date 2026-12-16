import { test, expect } from "@playwright/test";
import { MOCK_IPC } from "./mock-ipc.mjs";
import { colorHex, keyboardColor, lightingEffect } from "./keyboard-lighting.mjs";
import { openWorkspace, openPowerArea } from "./workspace.mjs";
import { profileSaveDialog, saveProfileButton } from "./profile-review.mjs";

test.beforeEach(async ({ page }) => {
  await page.addInitScript({ content: MOCK_IPC });
  await page.goto("/");
});

async function bounds(...controls) {
  return Promise.all(controls.map(async control => {
    await expect(control).toBeVisible();
    return control.boundingBox();
  }));
}

const bottom = box => box.y + box.height;
const center = box => box.y + box.height / 2;

function expectAligned(positions) {
  expect(Math.max(...positions) - Math.min(...positions)).toBeLessThan(1);
}

test("风扇实况在策略上方，模式与偏移随窗口对齐和换行", async ({ page }) => {
  await page.setViewportSize({ width: 1100, height: 820 });
  await page.evaluate(() => {
    const { fan } = window.__uiFixture;
    fan.availableModes.push(8);
    fan.currentMode = 8;
  });
  await openWorkspace(page, "性能与散热");
  const live = page.getByRole("region", { name: "风扇实况", exact: true });
  const strategy = page.getByRole("region", { name: "整机策略", exact: true });
  const label = strategy.getByText("风扇模式", { exact: true });
  const offsetLabel = strategy.getByText("加速偏移", { exact: true });
  const modes = strategy.getByRole("radiogroup", { name: "风扇模式", exact: true });
  const offset = strategy.getByRole("slider", { name: "加速偏移", exact: true });
  for (const width of [1100, 900, 390, 375]) {
    await page.setViewportSize({ width, height: 820 });
    if (width < 700) await expect(page.locator(".ccc-shell")).toHaveClass(/\bis-collapsed\b/);
    const [title, buttons, slider] = await bounds(label, modes, offset);
    const [gauges, controls, offsetTitle] = await bounds(live, strategy, offsetLabel);
    expectAligned([title.x, buttons.x]);
    expect(bottom(gauges)).toBeLessThan(controls.y);
    expect(buttons.y).toBeGreaterThan(bottom(title));
    if (width === 1100) {
      expect(buttons.x + buttons.width).toBeLessThan(slider.x);
      expect(Math.abs(title.y - offsetTitle.y)).toBeLessThan(3);
    } else {
      expectAligned([buttons.x, slider.x]);
      expectAligned([buttons.x + buttons.width, slider.x + slider.width]);
      expect(bottom(buttons)).toBeLessThan(slider.y);
    }
    if (width < 700) {
      const rows = await modes.getByRole("radio").evaluateAll(items => {
        const counts = new Map();
        for (const item of items) {
          const top = Math.round(item.getBoundingClientRect().top);
          counts.set(top, (counts.get(top) ?? 0) + 1);
        }
        return [...counts.values()];
      });
      expect(rows).toEqual([2, 2]);
    }
  }
  const edit = strategy.getByRole("button", { name: "编辑曲线", exact: true });
  await edit.scrollIntoViewIfNeeded();
  await expect(strategy.getByRole("button", { name: "恢复设置", exact: true })).toHaveCount(0);
  const [curve, backToTop] = await bounds(edit, page.getByRole("button", { name: "返回顶部", exact: true }));
  expect(curve.x + curve.width).toBeLessThan(backToTop.x);
});

test("配置档案的创建入口和保存弹窗在宽窄窗口保持对齐", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await openPowerArea(page, "配置档案");
  const capture = page.getByRole("button", { name: "保存当前配置", exact: true });
  const importFile = page.getByRole("button", { name: "导入档案", exact: true });
  expectAligned((await bounds(capture, importFile)).map(bottom));
  await capture.click();
  const editor = profileSaveDialog(page);
  const name = editor.getByRole("textbox", { name: "档案名", exact: true });
  const cancel = editor.getByRole("button", { name: "取消", exact: true });
  const save = saveProfileButton(page);
  await expect(save).toBeDisabled();
  await name.fill("隔离档案对齐测试");
  await expect(save).toBeEnabled();
  await page.setViewportSize({ width: 360, height: 720 });
  const [inputBox, cancelBox, saveBox] = await bounds(name, cancel, save);
  expect(saveBox.y).toBeGreaterThan(bottom(inputBox));
  expectAligned([cancelBox.y, saveBox.y]);
  expect(saveBox.x + saveBox.width).toBeLessThan(360);
});

const lightingSection = (panel, name) => panel.getByRole("region", { name, exact: true });

test("同色灯光在键盘下按模式、设置、颜色排列，窄窗纵向展开", async ({ page }) => {
  await openWorkspace(page, "键盘与灯光");
  const panel = page.getByRole("region", { name: "键盘灯光", exact: true });
  const mode = lightingSection(panel, "灯效模式");
  const settings = lightingSection(panel, "灯效设置");
  const colors = lightingSection(panel, "灯效颜色");
  const modes = mode.getByRole("radiogroup", { name: "灯效", exact: true });
  await expect(modes.getByRole("radio")).toHaveCount(9);
  for (const name of ["同色", "分区", "呼吸", "循环", "波浪", "舞动", "节奏", "闪烁", "随机"]) {
    await expect(modes.getByRole("radio", { name, exact: true })).toBeVisible();
  }
  const solid = modes.getByRole("radio", { name: "同色", exact: true });
  await solid.click();
  await expect(solid).toBeChecked();
  for (const [section, name] of [[mode, "灯效模式"], [settings, "灯效设置"], [colors, "灯效颜色"]]) {
    await expect(section.getByRole("heading", { name, exact: true })).toBeVisible();
  }
  const editor = keyboardColor(colors, "键盘颜色");
  const brightness = settings.getByRole("slider", { name: "亮度", exact: true });
  const board = panel.getByRole("img", { name: "全键盘背光示意" });
  for (const width of [1440, 900, 360]) {
    await page.setViewportSize({ width, height: 900 });
    const [preview, effects, config, picker, level, color] = await bounds(board, mode, settings, colors, brightness, editor);
    expect(Math.min(effects.y, config.y, picker.y)).toBeGreaterThanOrEqual(bottom(preview));
    if (width === 1440) {
      expectAligned([effects.y, config.y, picker.y]);
      expect(config.x).toBeGreaterThanOrEqual(effects.x + effects.width - 1);
      expect(picker.x).toBeGreaterThanOrEqual(config.x + config.width - 1);
    } else {
      expect(config.y).toBeGreaterThanOrEqual(bottom(effects));
      expect(picker.y).toBeGreaterThanOrEqual(bottom(config));
      expectAligned([effects.x, config.x, picker.x]);
      expectAligned([effects.width, config.width, picker.width]);
    }
    for (const [control, section] of [[level, config], [color, picker]]) {
      expect(control.x).toBeGreaterThanOrEqual(section.x);
      expect(control.x + control.width).toBeLessThanOrEqual(section.x + section.width + 1);
    }
  }
});

test("分区灯光的灯区标签、开关和颜色编辑器在各窗口内可访问", async ({ page }) => {
  await openWorkspace(page, "键盘与灯光");
  const panel = page.getByRole("region", { name: "键盘灯光", exact: true });
  const settings = lightingSection(panel, "灯效设置");
  const tabs = settings.getByRole("tablist", { name: "编辑灯区" });
  await expect(tabs.getByRole("tab")).toHaveCount(3);
  await expect(tabs.getByRole("tab", { name: "左区", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(lightingEffect(panel, "分区")).toBeChecked();
  await tabs.getByRole("tab", { name: "右区", exact: true }).click();
  await expect(keyboardColor(panel, "左区颜色")).toBeHidden();
  const editor = keyboardColor(lightingSection(panel, "灯效颜色"), "右区颜色");
  const controls = [
    tabs,
    settings.getByRole("switch", { name: "右区开关", exact: true }),
    editor.locator(".ccc-color-picker-plane"),
    editor.getByRole("slider", { name: "色相", exact: true }),
    colorHex(editor),
  ];
  for (const width of [1440, 900, 390, 320]) {
    await page.setViewportSize({ width, height: 960 });
    const [card, ...positions] = await bounds(panel, ...controls);
    for (const control of positions) {
      expect(control.x).toBeGreaterThanOrEqual(card.x);
      expect(control.x + control.width).toBeLessThanOrEqual(card.x + card.width + 1);
    }
  }
});

test("键盘设置保持三个入口，支持的独立灯条从灯光卡打开弹窗", async ({ page }) => {
  await page.evaluate(() => {
    window.__uiFixture.keymap = { revision: "keymap-layout", configuration: { devices: [
      { device: "keyboard", enabled: false, bindings: [] }, { device: "mouse", enabled: false, bindings: [] }] },
      runtime: { running: false, error: null } };
    const current = { kind: "x170", settings: { enabled: true, brightness: 3, speed: 1, effect: "static", color: { r: 255, g: 0, b: 0 } } };
    window.__uiFixture.lightBar = { kind: "x170", revision: "lightbar-layout", current,
      initial: null, blockedReason: null, warnings: [], presets: [current] };
  });
  await openWorkspace(page, "键盘与灯光");
  const settings = page.getByRole("region", { name: "键盘设置", exact: true });
  const cards = ["按键映射与宏", "原厂热键与屏显", "灯光策略与外围灯区"]
    .map(name => settings.getByRole("region", { name, exact: true }));
  await expect(settings.getByRole("region")).toHaveCount(3);
  const entry = cards[2].getByRole("button", { name: "独立灯条", exact: true });
  await expect(entry).toHaveAttribute("aria-haspopup", "dialog");
  for (const width of [1440, 360]) {
    await page.setViewportSize({ width, height: 900 });
    const boxes = await bounds(...cards);
    expectAligned(boxes.map(box => box.width));
    if (width === 1440) expectAligned(boxes.map(box => box.y));
    else {
      expectAligned(boxes.map(box => box.x));
      for (const [index, box] of boxes.slice(1).entries()) expect(box.y).toBeGreaterThanOrEqual(bottom(boxes[index]));
    }
    for (const card of cards) {
      const art = card.locator("svg.ccc-keyboard-entry-art");
      const [title, status, info, heading, graphic] = await bounds(card.getByRole("heading"), card.getByRole("status"),
        card.getByRole("button", { name: "详情", exact: true }), card.locator(".ccc-group-heading"), art);
      expectAligned([title.y, info.y]);
      expect(status.y).toBeGreaterThanOrEqual(bottom(title));
      expect(info.x).toBeGreaterThanOrEqual(Math.max(title.x + title.width, status.x + status.width));
      expect(graphic.y).toBeGreaterThanOrEqual(bottom(heading));
      expect(graphic.height).toBeGreaterThanOrEqual(56);
      await expect(art).toHaveAttribute("aria-hidden", "true");
      await expect(art).toHaveCSS("pointer-events", "none");
    }
    const [hotkeyAction, lightingAction] = await bounds(cards[1].getByRole("button", { name: "配置热键", exact: true }),
      cards[2].getByRole("button", { name: "配置灯光参数", exact: true }));
    expect(hotkeyAction.height).toBeLessThanOrEqual(40);
    expect(lightingAction.height).toBeLessThanOrEqual(40);
  }
  await entry.click();
  const dialog = page.getByRole("dialog", { name: "配置独立灯条", exact: true });
  await expect(dialog.getByRole("status")).toHaveText("X170 · 开启 · 静态");
  await dialog.getByRole("button", { name: "完成编辑", exact: true }).click();
  await expect(entry).toBeFocused();
});

test("麦克风与两张紧凑设备卡组成双列，窄窗按顺序回流", async ({ page }) => {
  await page.evaluate(() => {
    const data = window.__uiFixture;
    data.touchpad = { revision: "touchpad-align", current: { devices: ["ACPI\\I2C0001\\0"], enabled: true, saved: 1 }, blockedReason: null };
    data.microphones = { revision: "microphone-align", current: { endpoints: [
      { id: "mic-A", name: "内置麦克风", muted: false }, { id: "mic-B", name: "USB麦克风", muted: false },
    ], saved: 0 }, blockedReason: null };
  });
  await openWorkspace(page, "设备配置");
  const cards = ["触摸板", "麦克风静音", "飞行模式"].map(name => {
    const panel = page.getByRole("region", { name, exact: true });
    return [panel, panel.locator(".ccc-device-status-preview > svg"), panel.locator(".ccc-device-status > .ccc-setting-control")];
  });
  for (const [width, stacked] of [[1440, false], [1250, false], [760, true], [360, true]]) {
    await page.setViewportSize({ width, height: 1000 });
    const [touchpad, mic, airplane] = await Promise.all(cards.map(card => bounds(...card)));
    const [touchPanel, touchArt, touchControl] = touchpad;
    const [micPanel, micArt, micControl] = mic;
    const [planePanel, planeArt, planeControl] = airplane;
    expect(micControl.y).toBeGreaterThan(bottom(micArt));
    expectAligned([center(planeArt), center(planeControl)]);
    if (stacked) {
      expectAligned([touchPanel.x, micPanel.x, planePanel.x]);
      expect(micPanel.y).toBeGreaterThan(bottom(touchPanel));
      expect(planePanel.y).toBeGreaterThan(bottom(micPanel));
    } else {
      expectAligned([touchPanel.y, micPanel.y]);
      expectAligned([touchPanel.x, planePanel.x]);
      expectAligned([bottom(micPanel), bottom(planePanel)]);
      expect(micPanel.x).toBeGreaterThan(touchPanel.x + touchPanel.width);
      expectAligned([center(touchArt), center(touchControl)]);
    }
  }
});

test("主操作在浅深主题共用操作蓝、胶囊形和焦点环", async ({ page }) => {
  await openPowerArea(page, "配置档案");
  await page.getByRole("region", { name: "内置档案", exact: true })
    .getByRole("button", { name: /^安静办公/ }).click();
  const button = page.getByRole("region", { name: "档案预览", exact: true })
    .getByRole("button", { name: "应用档案", exact: true });
  await expect(button).toBeEnabled();

  const colors = () => button.evaluate(element => {
    const context = document.createElement("canvas").getContext("2d");
    const luminance = color => {
      context.clearRect(0, 0, 1, 1);
      context.fillStyle = color;
      context.fillRect(0, 0, 1, 1);
      const [red, green, blue, alpha] = context.getImageData(0, 0, 1, 1).data;
      if (alpha !== 255) throw new Error(`主按钮颜色应为实色：${color}`);
      const linear = channel => channel <= 10 ? channel / (255 * 12.92) : ((channel / 255 + 0.055) / 1.055) ** 2.4;
      return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
    };
    const { color, backgroundColor, backgroundImage, boxShadow } = getComputedStyle(element);
    const [dark, light] = [luminance(color), luminance(backgroundColor)].sort((a, b) => a - b);
    return { backgroundColor, backgroundImage, boxShadow, contrast: (light + 0.05) / (dark + 0.05) };
  });

  for (const theme of ["light", "dark"]) {
    await page.evaluate(theme => { document.documentElement.dataset.theme = theme; }, theme);
    const normal = await colors();
    await button.hover();
    const hover = await colors();
    await page.mouse.down();
    try {
      const pressed = await colors();
      for (const { backgroundColor, contrast, backgroundImage, boxShadow } of [normal, hover, pressed]) {
        expect(backgroundColor).toBe("rgb(58, 131, 247)");
        expect(contrast).toBeGreaterThanOrEqual(3);
        expect(backgroundImage).toBe("none");
        expect(boxShadow).toBe("none");
      }
    } finally {
      await page.mouse.move(0, 0);
      await page.mouse.up();
    }
    await page.keyboard.press("Tab");
    await button.focus();
    await expect(button).toHaveCSS("border-radius", "9999px");
    await expect(button).toHaveCSS("outline-style", "solid");
    await expect(button).toHaveCSS("outline-width", "2px");
    await expect(button).toHaveCSS("outline-color", "rgb(0, 113, 227)");
  }
});

test("各工作区的按钮及可操作控件在浅深主题使用扁平色面", async ({ page }) => {
  const controls = page.locator([
    ".ccc-button", ".ccc-tabs-tab", ".ccc-segmented", ".ccc-segmented-option", ".ccc-checkbox-box",
    ".ccc-switch-track", ".ccc-switch-thumb", ".ccc-radio", ".ccc-field", "label.ccc-surface",
    '.ccc-range:not([data-appearance="hue"]) .ccc-range-track', ".ccc-range-thumb", ".ccc-lighting-board-key",
  ].join(", "));
  const workspaces = [
    ["概览", "CPU"], ["性能与散热", "散热控制"], ["键盘与灯光", "键盘灯光"],
    ["电源与档案", "电池与充电"], ["设备配置", "屏幕显示"], ["设置", "外观"],
  ];
  for (const [pageName, heading] of workspaces) {
    await openWorkspace(page, pageName);
    await expect(page.getByRole("heading", { name: heading, exact: true })).toBeVisible();
    for (const theme of ["light", "dark"]) {
      await page.evaluate(theme => { document.documentElement.dataset.theme = theme; }, theme);
      const raised = await controls.evaluateAll(elements => elements.filter(element => element.getClientRects().length > 0)
        .filter(element => {
          const style = getComputedStyle(element);
          return style.boxShadow !== "none" || style.backgroundImage !== "none" || style.filter.includes("drop-shadow");
        }).map(element => element.getAttribute("aria-label") ?? element.className));
      expect(raised, `${pageName} · ${theme}`).toEqual([]);
    }
  }
});

test("实底面板与工作区分层，较高对比度和减少透明度可辨", async ({ page }) => {
  const shell = page.locator(".ccc-shell");
  const workspace = page.getByRole("main", { name: "概览", exact: true });
  const panel = workspace.getByRole("region", { name: "当前模式", exact: true });
  const transparent = "rgba(0, 0, 0, 0)";

  for (const theme of ["light", "dark"]) {
    await page.evaluate(theme => { document.documentElement.dataset.theme = theme; }, theme);
    const paint = await workspace.evaluate(node => getComputedStyle(node).backgroundColor);
    await expect(panel).not.toHaveCSS("background-color", paint);
    await expect(panel).not.toHaveCSS("border-top-color", transparent);
    await expect(panel).toHaveCSS("border-top-width", "1px");
    await expect(panel).toHaveCSS("border-radius", "18px");
    await expect(panel).toHaveCSS("box-shadow", "none");
  }

  await page.emulateMedia({ contrast: "more" });
  await expect(panel).not.toHaveCSS("border-top-color", transparent);
  await page.emulateMedia({ forcedColors: "active", contrast: "no-preference" });
  await expect(panel).not.toHaveCSS("border-top-color", transparent);
  await page.emulateMedia({ forcedColors: "none" });

  const session = await page.context().newCDPSession(page);
  await session.send("Emulation.setEmulatedMedia", {
    features: [{ name: "prefers-reduced-transparency", value: "reduce" }],
  });
  await expect(shell).toHaveCSS("backdrop-filter", "none");
  await expect(shell).toHaveCSS("background-image", "none");
});
