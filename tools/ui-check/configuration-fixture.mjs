export function installConfigurationFixture(supply) {
  const data = window.__uiFixture;
  data.supplyMode = supply;
  data.supplyModeRevision = 0;
  data.calibrationSupported = true;
  data.platform = { deepS5: true, warnings: [], powerDelivery: { revision: "pd-0", encoding: "adapterV1", currentLevel: 1, currentValid: true,
    availableLevels: [1, 2, 4], zeroBased: false, adapterWatts: 100, initial: null, restoreBlockedReason: null, blockedReason: null } };
  data.usb = { revision: "usb-0", plans: [
    "381b4222-f694-41f0-9685-ff5bb260df2e", "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c", "22222222-2222-2222-2222-222222222222",
  ].map(id => ({ id, ac: false, dc: true })), initial: [], acBlockedReason: null, dcBlockedReason: null, restoreBlockedReason: null };
  data.lan = { revision: "lan-0", frame: { devices: [{
    identity: { instance: "00000000-0000-0000-0000-000000000001", pnpId: "PCI\\ISOLATED\\1", driver: "隔离驱动" },
    name: "隔离网卡", values: { selectiveSuspend: false, deviceSleepOnDisconnect: null, wakeOnMagicPacket: false,
      wakeOnPattern: false, arpOffload: null, nsOffload: null, rsnRekeyOffload: null, d0PacketCoalescing: null },
  }] }, initial: [], lastError: null, blockedReason: null };
  data.keymap = { revision: "keymap-0", configuration: { devices: [
    { device: "keyboard", enabled: true, bindings: [{ trigger: 30, action: { kind: "disable" } }] }, { device: "mouse", enabled: false, bindings: [] }] },
    runtime: { running: true, error: null } };
  data.profile.settings.powerDelivery = { level: 4, encoding: "adapterV1", adapterWatts: 100, availableLevels: [1, 2, 4] };
  data.profile.settings.usbPolicy = { plans: structuredClone(data.usb.plans) };
  data.profile.settings.display = { displays: [{ ...data.display.displays[0].current, frequency: 144 }] };
}
