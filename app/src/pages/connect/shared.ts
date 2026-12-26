// What the connection page and its parts share: the kinds of adapter, the
// remembered Bluetooth adapter and a few small helpers.
import { call, type SerialPortInfo, type VehicleGenerationInfo } from "../../api";
import { translator } from "../../i18n";

const tr = translator("caruspex::ConnectPage");

// CAN FD goes through SocketCAN and J2534 devices only.
export const canFdPossible = (spec: string) => spec.startsWith("socketcan:") || spec.startsWith("j2534:");

// The values of core/Elm327.cpp: kProtocolOrderKLineFirst, kProtocolOrderCanFirst.
export const ORDER_KLINE_FIRST = "54312678";
export const ORDER_CAN_FIRST = "67891543";
// kProtocolOrderWithoutCan: the backend then opens nothing that leads over CAN.
export const ORDER_WITHOUT_CAN = "54312";

// A Toyota 4Runner of 2003 or 2004 (vin_never_over_can of the catalog): even
// an attempt over CAN can upset the calibration of its stability control.
const VIN_WITHOUT_CAN = /^JTE[BZ][UT]1[47]R[0-9X][34][A-Z0-9]{7}$/i;

// Whether one of the cars of the garage must never be asked over CAN.
export const garageWithoutCan = (cars: { vin: string }[]) => cars.some((c) => VIN_WITHOUT_CAN.test(c.vin.trim()));

// The year a newly picked generation starts with. Where the first years must
// not be asked over CAN it is the last of those, so that CAN takes somebody
// who sets a later year.
export const startYear = (g: VehicleGenerationInfo, usual: number) => g.noCanUntil || usual;

// The protocols to try: those of the chosen car, else the setting. Without a
// choice a car of the garage may be the one at the cable; a truck is not.
export function protocolOrderFor(
  choice: { generation: VehicleGenerationInfo | null; year: number; truck: boolean },
  setting: string,
  cars: { vin: string }[],
): string {
  const g = choice.generation;
  if (g ? choice.year <= g.noCanUntil : !choice.truck && garageWithoutCan(cars)) return ORDER_WITHOUT_CAN;
  if (g?.protocolOrder) return g.protocolOrder;
  return setting === "can" ? ORDER_CAN_FIRST : ORDER_KLINE_FIRST;
}

// "vci": a professional interface through the J2534 driver of its maker.
// "bmw": BMW's E series on the K-line, which goes to its own page.
// "dcan": the same K+DCAN cable with its switch on D-CAN, a connection like
// any other.
export type Mode = "cable" | "wifi" | "demo" | "replay" | "ble" | "enet" | "can" | "vci" | "bmw" | "dcan";

export interface BleChoice {
  id: string;
  name: string;
  kinds: number;
  label: string;
  // Recognised as an OBD adapter by the scan, or connected before; its
  // signal in dBm.
  adapter?: boolean;
  rssi?: number;
  // Android asks for the PIN when it connects.
  unpaired?: boolean;
}

export interface CanChoice {
  label: string;
  // Empty for a J2534 device that only has a 32 bit driver.
  spec: string;
}

export const CAN_RATES = [500000, 250000, 125000, 1000000];

// The last Bluetooth adapter is offered again without a new scan
// (QSettings connect/bleId, connect/bleName, connect/bleKinds).
export const BLE_KEYS = { id: "caruspex.connect.bleId", name: "caruspex.connect.bleName", kinds: "caruspex.connect.bleKinds" };

function readStored(key: string): string {
  try {
    return localStorage.getItem(key) ?? "";
  } catch {
    return "";
  }
}

export function writeStored(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Private window or blocked storage: the adapter is simply not remembered.
  }
}

// The ways that lead to a real car. The one that worked last is chosen at
// the next start; the demo car and a recording are not.
const REAL_MODES: readonly Mode[] = ["cable", "ble", "wifi", "enet", "can", "vci", "dcan"];
const ANDROID_MODES: readonly Mode[] = ["cable", "ble", "wifi"];
// iOS gives apps no USB.
const IOS_MODES: readonly Mode[] = ["ble", "wifi"];
const MODE_KEY = "caruspex.connect.mode";

export function rememberMode(mode: Mode): void {
  if (REAL_MODES.includes(mode)) writeStored(MODE_KEY, mode);
}

// Without a remembered way: the cable, on a phone Bluetooth, which most
// adapters for phones have.
export function initialMode(system: "desktop" | "android" | "ios"): Mode {
  const last = readStored(MODE_KEY) as Mode;
  const modes = { desktop: REAL_MODES, android: ANDROID_MODES, ios: IOS_MODES }[system];
  if (modes.includes(last)) return last;
  return system === "desktop" ? "cable" : "ble";
}

// The search over all serial ports found the adapter on this port and is
// connected with it. The page shows that way, whatever stood there before,
// and remembers it: "connected" came first and kept the way of the page.
export function takeFoundPort(
  ports: SerialPortInfo[],
  device: string,
  set: { mode: (m: Mode) => void; port: (device: string) => void },
): void {
  if (!ports.some((p) => p.device === device)) return;
  set.mode("cable");
  set.port(device);
  rememberMode("cable");
}

export function autoBle(): BleChoice {
  return { id: "", name: "", kinds: 0, label: tr("Automatisch suchen") };
}

export function initialBle(): { items: BleChoice[]; selected: string } {
  const items = [autoBle()];
  const lastId = readStored(BLE_KEYS.id);
  if (!lastId) return { items, selected: "" };
  const lastName = readStored(BLE_KEYS.name);
  const kinds = Number(readStored(BLE_KEYS.kinds) || "1") || 1;
  items.push({ id: lastId, name: lastName, kinds, label: lastName || lastId, adapter: true });
  return { items, selected: lastId };
}

export function currentYear(): number {
  return new Date().getFullYear();
}

export function portLabel(p: SerialPortInfo): string {
  let label = p.device;
  if (p.description) label += `  ·  ${p.description}`;
  if (p.chipGuess) label += `  [${p.chipGuess}]`;
  return label;
}

// Connector::None of the catalog (crates/caruspex-vehicles/src/catalog.rs).
const NO_SOCKET = 0;

// "none": the series ended before 1977, before the first car that could be
// read out. "unknown": the catalog knows of no socket, which does not mean
// that there is none. The same line as in diagnosis_text (catalog.rs).
export type SocketGap = "none" | "unknown";

export function socketGap(generation: VehicleGenerationInfo, connector: number): SocketGap | null {
  if (connector !== NO_SOCKET) return null;
  return generation.yearTo > 0 && generation.yearTo < 1977 ? "none" : "unknown";
}

// Whether the catalog knows of no diagnostic socket for this car. A failed
// question is no answer: then the way to the adapter stays as it is.
export async function hasNoSocket(generation: VehicleGenerationInfo | null, year: number): Promise<boolean> {
  if (!generation) return false;
  return call("catalog_diagnosis", { generationId: generation.id, year }).then(
    (info) => info != null && socketGap(generation, info.connector) !== null,
    () => false,
  );
}

export const defaultSocketHint = () =>
  tr(
    "Die OBD-Buchse sitzt fast immer im Fußraum auf der Fahrerseite, " +
      "unter dem Lenkrad oder hinter einer kleinen Klappe.",
  );

// What was set in the same moment and is not in the state yet.
export interface ConnectOverride {
  mode?: Mode;
  port?: string;
  bleId?: string;
}

// startConnect of the page: connects with the current choice, or with
// another way that was just set.
export type StartConnect = (override?: ConnectOverride) => void;

// The values the handlers read when they run outside a render (app events
// that connect right after changing the mode or the port).
export interface ConnectLatest {
  mode: Mode;
  port: string;
  address: string;
  replayPath: string;
  replayRealTime: boolean;
  ble: { items: BleChoice[]; selected: string };
  enetHost: string;
  canDevices: CanChoice[];
  canIndex: number;
  canRate: number;
  // The driver of the VCI menu as "j2534:<dll>", empty without one.
  vciSpec: string;
  canFd: boolean;
  truck: boolean;
  truckRate: number;
  generation: VehicleGenerationInfo | null;
  year: number;
  connected: boolean;
  connecting: boolean;
}
