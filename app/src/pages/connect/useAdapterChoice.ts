// The adapter part of the connection page: the way to the car with its
// settings, and the lists of serial ports and CAN interfaces.
import { useCallback, useEffect, useState, type RefObject } from "react";
import { call, type SerialPortInfo } from "../../api";
import { translator } from "../../i18n";
import { isAndroid, isIos } from "../../lib/platform";
import { initialMode, type CanChoice, type ConnectLatest, type Mode } from "./shared";
import { driverFor, j2534Label, listJ2534, storeBrand, storedBrand, storeOwnDll, vciDrivers, type VciDriver } from "./vci";

const tr = translator("caruspex::ConnectPage");
const tv = translator("caruspex::Vci");

export function useAdapterChoice(latest: RefObject<ConnectLatest>) {
  const [mode, setModeState] = useState<Mode>(() => initialMode(isIos ? "ios" : isAndroid ? "android" : "desktop"));
  const [hasBle, setHasBle] = useState(true);

  // Cable
  const [ports, setPorts] = useState<SerialPortInfo[]>([]);
  const [port, setPort] = useState("");
  // Wi-Fi
  const [address, setAddress] = useState("192.168.0.10:35000");
  // Replay
  const [replayPath, setReplayPath] = useState("");
  const [replayRealTime, setReplayRealTime] = useState(false);
  // ENET
  const [enetHost, setEnetHost] = useState("");
  // CAN
  const [canDevices, setCanDevices] = useState<CanChoice[]>([]);
  const [canIndex, setCanIndex] = useState(0);
  const [canRate, setCanRate] = useState(500000);
  // The VCI menu: the maker, and its J2534 driver
  const [vciBrand, setVciBrandState] = useState(storedBrand);
  const [vciList, setVciList] = useState<VciDriver[]>([]);
  const [vciSpec, setVciSpec] = useState("");
  // CAN FD, off by default; only SocketCAN and J2534 devices offer it.
  const [canFd, setCanFd] = useState(false);
  // A truck or bus over SAE J1939, with the bit rate (0: 250, then 500).
  const [truck, setTruck] = useState(false);
  const [truckRate, setTruckRate] = useState(0);

  // --- Lists -----------------------------------------------------------------------------

  // Fills the port list and keeps the previous choice when it is still there.
  const refreshPorts = useCallback(async (): Promise<SerialPortInfo[]> => {
    let list: SerialPortInfo[] = [];
    try {
      list = await call("list_serial_ports");
    } catch {
      list = [];
    }
    setPorts(list);
    setPort((previous) => (previous && list.some((p) => p.device === previous) ? previous : ""));
    return list;
  }, []);

  // Lists the CAN interfaces of this computer again: J2534, SocketCAN, then
  // every serial port as a possible SLCAN stick.
  const refreshCanDevices = useCallback(async () => {
    const [j2534, vendors, socketCan, serial] = await Promise.all([
      listJ2534(),
      call("list_can_vendor_channels").catch(() => []),
      call("list_socketcan_interfaces").catch(() => [] as string[]),
      call("list_serial_ports").catch(() => [] as SerialPortInfo[]),
    ]);
    const items: CanChoice[] = [];
    for (const d of j2534) items.push({ label: `J2534 · ${j2534Label(d)}`, spec: d.usable ? `j2534:${d.library}` : "" });
    const drivers = vciDrivers(j2534);
    setVciList(drivers);
    setVciSpec((now) => (now && drivers.some((d) => d.spec === now) ? now : driverFor(drivers, storedBrand())));
    for (const v of vendors ?? []) items.push({ label: v.label, spec: v.spec });
    for (const name of socketCan ?? []) items.push({ label: `SocketCAN · ${name}`, spec: `socketcan:${name}` });
    for (const p of serial ?? []) items.push({ label: `SLCAN · ${p.device}`, spec: `slcan:${p.device}` });
    const { canDevices: before, canIndex: index } = latest.current;
    const previous = before[index]?.spec ?? "";
    const keep = items.findIndex((i) => i.spec === previous);
    setCanDevices(items);
    setCanIndex(keep >= 0 ? keep : 0);
  }, []);

  useEffect(() => {
    void refreshPorts();
    void refreshCanDevices();
    call("app_info")
      .then((info) => {
        const ble = info?.hasBle ?? true;
        setHasBle(ble);
        if (!ble) setModeState((m) => (m === "ble" ? "cable" : m));
      })
      .catch(() => undefined);
  }, [refreshPorts, refreshCanDevices]);

  const setMode = (m: Mode) => setModeState(m);

  const setVciBrand = (id: string) => {
    storeBrand(id);
    setVciBrandState(id);
    setVciSpec(driverFor(vciList, id));
  };

  const pickVciDll = async () => {
    const path = await call("pick_open_path", {
      title: tv("Treiber-DLL wählen"),
      filters: [{ name: tv("J2534-Treiber (*.dll)"), extensions: ["dll"] }],
    }).catch(() => null);
    if (!path) return;
    storeOwnDll(path);
    await refreshCanDevices();
    setVciSpec(`j2534:${path}`);
  };

  const pickReplay = async () => {
    const [recording, all] = tr("Caruspex-Aufnahme (*.jsonl);;Alle Dateien (*)").split(";;");
    const path = await call("pick_open_path", {
      title: tr("Aufnahme wählen"),
      filters: [
        { name: recording ?? "", extensions: ["jsonl"] },
        { name: all ?? "", extensions: ["*"] },
      ],
    }).catch(() => null);
    if (path) setReplayPath(path);
  };

  return {
    mode,
    setMode,
    hasBle,
    ports,
    port,
    setPort,
    address,
    setAddress,
    replayPath,
    setReplayPath,
    replayRealTime,
    setReplayRealTime,
    enetHost,
    setEnetHost,
    canDevices,
    canIndex,
    setCanIndex,
    canRate,
    setCanRate,
    vciBrand,
    setVciBrand,
    vciList,
    vciSpec,
    setVciSpec,
    pickVciDll,
    canFd,
    setCanFd,
    truck,
    setTruck,
    truckRate,
    setTruckRate,
    refreshPorts,
    refreshCanDevices,
    pickReplay,
  };
}

export type AdapterChoice = ReturnType<typeof useAdapterChoice>;
