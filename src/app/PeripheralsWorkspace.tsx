import { useCallback, useEffect, useId, useRef, useState } from "react";
import { readPeripheralBatteries, type PeripheralBatteryDevice, type PeripheralBatterySnapshot } from "../api/client";
import { Button } from "../components/Button";
import { Loading } from "../components/Loading";
import { BatteryArtwork } from "../components/control/BatteryArtwork";
import { PeripheralConnectionArtwork } from "../components/control/PeripheralConnectionArtwork";
import { TelemetryBackdrop } from "../components/control/TelemetryBackdrop";

const CONNECTION_LABELS = { bluetooth: "蓝牙", receiver: "2.4G 接收器", usb: "USB" } as const;
const REFRESH_INTERVAL_MS = 60_000;

function usePeripheralBatteries(active: boolean) {
  const [snapshot, setSnapshot] = useState<PeripheralBatterySnapshot | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const reading = useRef(false);
  const refresh = useCallback(async () => {
    if (reading.current) return;
    reading.current = true;
    setBusy(true);
    setError(null);
    try {
      setSnapshot(await readPeripheralBatteries());
    } catch (reason) {
      setSnapshot(null);
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      reading.current = false;
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    if (!active) return;
    void refresh();
    const timer = window.setInterval(refresh, REFRESH_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [active, refresh]);

  return { snapshot, error, busy, refresh };
}

function PeripheralTile({ device }: { device: PeripheralBatteryDevice }) {
  const { battery } = device;
  const measured = battery.status === "measured";
  const percent = measured ? battery.percent : null;
  const charging = measured && battery.charging === true;
  const low = percent !== null && percent <= 20;
  const status = measured ? charging ? "充电中" : low ? "电量偏低" : null : battery.reason;
  const tone = measured ? charging ? "charging" : low ? "low" : undefined : "unknown";

  return <li className="ccc-peripheral-tile" data-connection={device.connection} data-tone={tone}>
    <TelemetryBackdrop color="var(--peripheral-accent)" />
    <div className="ccc-peripheral-identity">
      <h3>{device.name}</h3>
      <p className="ccc-peripheral-details ccc-control-caption">
        <span>{CONNECTION_LABELS[device.connection]}</span>
        {status && <><span aria-hidden="true"> · </span><span className="ccc-peripheral-status">{status}</span></>}
      </p>
    </div>
    <div className="ccc-peripheral-meter-art">
      <BatteryArtwork percent={percent} charging={charging} />
    </div>
    <div className="ccc-peripheral-reading">
      <PeripheralConnectionArtwork connection={device.connection} />
      {measured
        ? <div className="ccc-peripheral-percent ccc-mono" role="meter" aria-label={`${device.name}电量`}
          aria-valuemin={0} aria-valuemax={100} aria-valuenow={battery.percent} aria-valuetext={`${battery.percent}%`}>
          <span aria-hidden="true">{battery.percent}<span className="ccc-peripheral-unit">%</span></span>
        </div>
        : <span className="ccc-peripheral-percent ccc-mono" role="img" aria-label="电量未知">—</span>}
    </div>
  </li>;
}

export function PeripheralsWorkspace({ active }: { active: boolean }) {
  const { snapshot, error, busy, refresh } = usePeripheralBatteries(active);
  const heading = useId();
  if (!active) return null;
  return <section className="ccc-control" aria-labelledby={heading}>
    <header className="ccc-peripheral-head">
      <h2 id={heading}>已连接外设</h2>
      <Button variant="secondary" size="compact" icon="refresh" busy={busy} onClick={() => void refresh()}>刷新</Button>
    </header>
    {error !== null ? <p className="ccc-control-error" role="alert">无法读取外设电量（{error}）</p> : null}
    {snapshot === null && error === null ? <Loading label="正在读取外设电量…" /> : null}
    {snapshot?.warnings.map(warning => <p key={warning} className="ccc-control-error" role="status">{warning}</p>)}
    {snapshot && (snapshot.devices.length > 0 ? <ul className="ccc-peripheral-list" aria-label="外设列表">
      {snapshot.devices.map(device => <PeripheralTile key={device.id} device={device} />)}
    </ul> : snapshot.warnings.length === 0 && <p className="ccc-control-caption">连接无线鼠标、键盘或耳机后，支持的设备会显示在这里。</p>)}
  </section>;
}
