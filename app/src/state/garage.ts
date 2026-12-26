// The garage (Garage.cpp): every car Caruspex has seen, recognised by its
// VIN, with the history of its checks, its trips, a fuel log and its service
// plan. The backend only stores the file; the rules live here.
import { call } from "../api";
import type { ConnectRoute, GarageBoard, GarageCar, GarageCheck, GarageFuel, GarageScan, GarageService, GarageTrip, MonitorRow } from "../api";
import { t, tn } from "../i18n";
import { createStore, useStore } from "../lib/store";
import { joinLimits, withReading } from "./limitHistory";

const G = "caruspex::Garage";

// locked: there is a garage file, but it could not be opened. Saving then
// would replace every car in it with the few of this session.
interface GarageState {
  cars: GarageCar[];
  loaded: boolean;
  locked: boolean;
}

export const garageStore = createStore<GarageState>({ cars: [], loaded: false, locked: false });

export function useGarage<S>(selector: (s: GarageState) => S): S {
  return useStore(garageStore, selector);
}

// Local time as ISO 8601 without zone, like QDateTime::toString(Qt::ISODate).
export function isoNow(date = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${p(date.getMonth() + 1)}-${p(date.getDate())}T${p(date.getHours())}:${p(date.getMinutes())}:${p(date.getSeconds())}`;
}

export function isoDate(date = new Date()): string {
  return isoNow(date).slice(0, 10);
}

export function parseIso(text: string): Date | null {
  if (!text) return null;
  const d = new Date(text.length === 10 ? `${text}T00:00:00` : text);
  return Number.isNaN(d.getTime()) ? null : d;
}

function uuid(): string {
  return typeof crypto !== "undefined" && "randomUUID" in crypto
    ? crypto.randomUUID()
    : `${Date.now().toString(16)}-${Math.random().toString(16).slice(2)}`;
}

let saveTimer: ReturnType<typeof setTimeout> | null = null;
let closed = false;

// All data is being deleted: nothing of this session is written any more,
// until the interface has loaded itself anew.
export function closeGarage(): void {
  closed = true;
  if (saveTimer) clearTimeout(saveTimer);
  if (retryTimer) clearTimeout(retryTimer);
  saveTimer = retryTimer = null;
}

function commit(cars: GarageCar[]): void {
  garageStore.set({ cars });
  if (closed) return;
  // Bundles quick successive changes into one write.
  if (saveTimer) clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    saveTimer = null;
    if (garageStore.get().locked) void loadGarage();
    else void call("garage_save", { cars: garageStore.get().cars });
  }, 150);
}

export function changeCar(vin: string, change: (car: GarageCar) => GarageCar | null): void {
  const cars = garageStore.get().cars;
  const i = cars.findIndex((c) => c.vin === vin);
  if (i < 0) return;
  const next = change(structuredClone(cars[i]!));
  if (!next) return;
  const copy = [...cars];
  copy[i] = next;
  commit(copy);
}

// A backup or a virus scanner holds the file for seconds, seldom longer.
// After these tries only the next change of the garage tries again.
const RETRY_MS = [5_000, 30_000, 120_000, 600_000];
let retryTimer: ReturnType<typeof setTimeout> | null = null;
let retries = 0;

// One reading at a time: of two that overlap, the later one would put the
// file in place of what the first has just added to it.
let loading: Promise<void> | null = null;

export function loadGarage(): Promise<void> {
  loading ??= readGarage().finally(() => {
    loading = null;
  });
  return loading;
}

async function readGarage(): Promise<void> {
  let stored: GarageCar[];
  try {
    stored = ((await call("garage_load")) ?? []).filter((c) => c.vin);
  } catch {
    garageStore.set({ loaded: true, locked: true });
    // A try that a change set off leaves the planned one as it is.
    if (!retryTimer && retries < RETRY_MS.length) {
      retryTimer = setTimeout(() => {
        retryTimer = null;
        void loadGarage();
      }, RETRY_MS[retries++]);
    }
    return;
  }
  if (retryTimer) clearTimeout(retryTimer);
  retryTimer = null;
  retries = 0;
  const { cars, locked } = garageStore.get();
  garageStore.set({ cars: stored, loaded: true, locked: false });
  // What this session noted while the file was locked goes into it now.
  if (locked && cars.length > 0) commit(addSession(stored, cars));
}

// The cars of the file with what a session without it has noted.
function addSession(stored: GarageCar[], session: GarageCar[]): GarageCar[] {
  const cars = [...stored];
  for (const now of session) {
    const i = cars.findIndex((c) => c.vin === now.vin);
    if (i < 0) {
      cars.push(now);
      continue;
    }
    const before = cars[i]!;
    // Every list of the session goes behind the stored one. The service
    // plan of a car that looked new is only the usual start.
    const joined = { ...before, ...now, firstSeen: before.firstSeen, name: now.name || before.name, note: now.note || before.note };
    joined.description = now.description || before.description;
    joined.checks = [...before.checks, ...now.checks];
    joined.trips = [...before.trips, ...now.trips];
    joined.fuel = [...before.fuel, ...now.fuel];
    joined.services = [...before.services, ...now.services.filter((s) => !before.services.some((b) => b.title === s.title))];
    if (before.scans && now.scans) joined.scans = joinScans(before.scans, now.scans);
    if (before.limits && now.limits) joined.limits = joinLimits(before.limits, now.limits);
    cars[i] = joined;
  }
  return cars;
}

export function findCar(vin: string): GarageCar | undefined {
  return garageStore.get().cars.find((c) => c.vin === vin);
}

// Templates for the "add service" dialog. Common intervals; the owner's
// manual knows the exact ones.
export function serviceTemplates(): GarageService[] {
  const make = (title: string, km: number, months: number): GarageService => ({
    id: "",
    title,
    intervalKm: km,
    intervalMonths: months,
    lastDate: "",
    lastKm: -1,
    note: "",
  });
  return [
    make(t(G, "Ölwechsel"), 15000, 12),
    make(t(G, "Inspektion"), 30000, 24),
    make(t(G, "Hauptuntersuchung (HU/AU)"), 0, 24),
    make(t(G, "Zahnriemen"), 120000, 72),
    make(t(G, "Bremsflüssigkeit"), 0, 24),
    make(t(G, "Innenraumfilter"), 15000, 12),
    make(t(G, "Luftfilter"), 30000, 24),
    make(t(G, "Zündkerzen"), 60000, 48),
    make(t(G, "Kühlmittel"), 0, 60),
    make(t(G, "Reifen wechseln (Sommer/Winter)"), 0, 6),
  ];
}

// Creates or updates the entry and marks it as seen now.
export function touchCar(vin: string, name: string, description: string, bodyStyle: number): void {
  if (!vin) return;
  const now = isoNow();
  const cars = [...garageStore.get().cars];
  let i = cars.findIndex((c) => c.vin === vin);
  if (i < 0) {
    // A new car starts with the items almost everybody needs.
    const services = serviceTemplates()
      .filter((s) => s.title === t(G, "Ölwechsel") || s.title === t(G, "Hauptuntersuchung (HU/AU)"))
      .map((s) => ({ ...s, id: uuid() }));
    cars.push({
      vin,
      name: "",
      description: "",
      bodyStyle: 0,
      note: "",
      firstSeen: now,
      lastSeen: now,
      checks: [],
      trips: [],
      fuel: [],
      services,
    });
    i = cars.length - 1;
  }
  const car = { ...cars[i]! };
  if (name) car.name = name;
  if (description) car.description = description;
  car.bodyStyle = bodyStyle;
  car.lastSeen = now;
  cars[i] = car;
  commit(cars);
}

// Adds a check. A second check within fifteen minutes replaces the first, so
// reading the faults three times in a row stays one entry. One that has no
// rating yet (the link was lost and came back) leaves the one that was there.
export function addCheck(vin: string, check: GarageCheck): void {
  changeCar(vin, (car) => {
    const last = car.checks[car.checks.length - 1];
    const lastWhen = last ? parseIso(last.when) : null;
    const when = parseIso(check.when);
    if (last && lastWhen && when && (when.getTime() - lastWhen.getTime()) / 1000 < 15 * 60) {
      car.checks[car.checks.length - 1] = check.score < 0 ? { ...check, score: last.score } : check;
    } else {
      car.checks.push(check);
    }
    car.lastSeen = check.when;
    return car;
  });
}

// The component tests (mode 06) of a reading, for their way to the limit.
export function addLimits(vin: string, rows: MonitorRow[], when = isoNow()): void {
  changeCar(vin, (car) => {
    const limits = withReading(car.limits, rows, when);
    return limits && { ...car, limits };
  });
}

export function setNote(vin: string, note: string): void {
  changeCar(vin, (car) => ({ ...car, note }));
}

// The model the owner picked, see modelKey() in lib/vehicleIdentity.ts.
export function setModel(vin: string, model: string): void {
  changeCar(vin, (car) => ({ ...car, model }));
}

// The owner's 3D model for the X-ray view; an empty path removes it.
export function setXrayModel(vin: string, path: string, turned: boolean): void {
  changeCar(vin, (car) => {
    const { xrayModel: _model, xrayModelTurned: _turned, ...rest } = car;
    return path ? { ...rest, xrayModel: path, xrayModelTurned: turned } : rest;
  });
}

// The owner's boards of live values (state/boards.ts); none removes them.
export function setBoards(vin: string, boards: GarageBoard[]): void {
  changeCar(vin, (car) => {
    const { boards: _boards, ...rest } = car;
    return boards.length > 0 ? { ...rest, boards } : rest;
  });
}

// The kinds of connection worth remembering; the demo car and recordings
// need no search.
export const REMEMBERED_KINDS = ["serial", "tcp", "ble", "can", "enet", "dcan"];

// Notes the way the connection to this car went, for the next connect.
export function rememberConnection(vin: string, route: ConnectRoute | null, adapter: string): void {
  if (!route || !REMEMBERED_KINDS.includes(route.kind) || !route.device) return;
  changeCar(vin, (car) => {
    const before = car.connection;
    const next: ConnectRoute = { ...route, adapter, when: isoNow() };
    // Unchanged apart from the time: no write for every connect.
    if (before && before.kind === next.kind && before.device === next.device && before.baud === next.baud && before.protocol === next.protocol && before.adapter === next.adapter) return null;
    return { ...car, connection: next };
  });
}

// The way to try first for a connection of this kind: the one of the car
// seen last that has one. The VIN only comes after connecting, so the car
// that was there last time is the best guess; a wrong guess costs one
// quiet attempt before the usual search.
export function rememberedRoute(cars: GarageCar[], kind: string): ConnectRoute | null {
  let best: GarageCar | null = null;
  for (const car of cars) {
    if (car.connection?.kind !== kind) continue;
    if (!best || car.lastSeen > best.lastSeen) best = car;
  }
  return best?.connection ?? null;
}

export function removeCar(vin: string): void {
  commit(garageStore.get().cars.filter((c) => c.vin !== vin));
}

// A trip that went on after a break comes a second time, with the same start:
// it takes the place of its first part.
export function addTrip(vin: string, trip: GarageTrip): void {
  changeCar(vin, (car) => ({ ...car, trips: [...car.trips.filter((t) => t.start !== trip.start), trip] }));
}

export function addFuel(vin: string, fuel: GarageFuel): void {
  changeCar(vin, (car) => {
    const list = [...car.fuel, fuel];
    list.sort((a, b) => (a.date !== b.date ? (a.date < b.date ? -1 : 1) : a.odometerKm - b.odometerKm));
    return { ...car, fuel: list };
  });
}

export function removeFuel(vin: string, index: number): void {
  changeCar(vin, (car) => {
    if (index < 0 || index >= car.fuel.length) return null;
    return { ...car, fuel: car.fuel.filter((_, i) => i !== index) };
  });
}

// Adds or replaces (same id) a service item.
export function setService(vin: string, service: GarageService): void {
  changeCar(vin, (car) => {
    const copy = { ...service, id: service.id || uuid() };
    const i = car.services.findIndex((s) => s.id === copy.id);
    const services = [...car.services];
    if (i >= 0) services[i] = copy;
    else services.push(copy);
    return { ...car, services };
  });
}

export function removeService(vin: string, id: string): void {
  changeCar(vin, (car) => ({ ...car, services: car.services.filter((s) => s.id !== id) }));
}

export function markServiceDone(vin: string, id: string, date: string, km: number): void {
  changeCar(vin, (car) => ({
    ...car,
    services: car.services.map((s) => (s.id === id ? { ...s, lastDate: date, lastKm: km } : s)),
  }));
}

// Latest known odometer reading of a car: last check or fuel entry.
export function latestOdometer(vin: string): number {
  const car = findCar(vin);
  if (!car) return -1;
  let best = -1;
  for (const c of car.checks) best = Math.max(best, c.odometerKm);
  for (const f of car.fuel) best = Math.max(best, f.odometerKm);
  return best;
}

export type ServiceState = "ok" | "soon" | "due" | "unknown";

export interface ServiceStatus {
  service: GarageService;
  state: ServiceState;
  kmLeft: number;
  daysLeft: number;
  byKm: boolean;
  text: string;
}

function addMonths(date: Date, months: number): Date {
  const d = new Date(date.getTime());
  const day = d.getDate();
  d.setDate(1);
  d.setMonth(d.getMonth() + months);
  const last = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
  d.setDate(Math.min(day, last));
  return d;
}

function daysBetween(a: Date, b: Date): number {
  const ua = Date.UTC(a.getFullYear(), a.getMonth(), a.getDate());
  const ub = Date.UTC(b.getFullYear(), b.getMonth(), b.getDate());
  return Math.round((ub - ua) / 86400000);
}

// Every service item with its state, most urgent first. currentKm < 0 means
// unknown.
export function serviceStatus(car: GarageCar, currentKm: number, today = new Date()): ServiceStatus[] {
  const out: ServiceStatus[] = [];
  for (const s of car.services) {
    const st: ServiceStatus = { service: s, state: "unknown", kmLeft: 0, daysLeft: 0, byKm: false, text: "" };
    let haveKm = false;
    let haveDays = false;
    const last = parseIso(s.lastDate);
    if (s.intervalKm > 0 && s.lastKm >= 0 && currentKm >= 0) {
      st.kmLeft = Math.round(s.lastKm + s.intervalKm - currentKm);
      haveKm = true;
    }
    if (s.intervalMonths > 0 && last) {
      st.daysLeft = daysBetween(today, addMonths(last, s.intervalMonths));
      haveDays = true;
    }
    if (!haveKm && !haveDays) {
      st.text =
        last || s.lastKm >= 0
          ? t(G, "Kilometerstand unbekannt, beim nächsten Verbinden berechnet")
          : t(G, "Noch nicht eingetragen, wann es zuletzt gemacht wurde");
      out.push(st);
      continue;
    }
    // Whichever limit comes first decides. A kilometre is roughly worth a
    // day here; good enough to pick the closer one.
    st.byKm = haveKm && (!haveDays || Math.trunc(st.kmLeft / 40) < st.daysLeft);
    const over = (haveKm && st.kmLeft < 0) || (haveDays && st.daysLeft < 0);
    const soon = (haveKm && st.kmLeft < 1500) || (haveDays && st.daysLeft < 30);
    st.state = over ? "due" : soon ? "soon" : "ok";
    if (st.byKm) {
      st.text = st.kmLeft >= 0 ? t(G, "noch %1 km", st.kmLeft) : t(G, "seit %1 km überfällig", -st.kmLeft);
    } else if (st.daysLeft >= 60) {
      st.text = tn(G, "noch etwa %n Monat(e)", Math.trunc(st.daysLeft / 30));
    } else if (st.daysLeft >= 0) {
      st.text = tn(G, "noch %n Tag(e)", st.daysLeft);
    } else {
      st.text = tn(G, "seit %n Tag(en) überfällig", -st.daysLeft);
    }
    out.push(st);
  }
  const rank: Record<ServiceState, number> = { due: 0, soon: 1, ok: 2, unknown: 3 };
  return out
    .map((s, i) => ({ s, i }))
    .sort((a, b) => rank[a.s.state] - rank[b.s.state] || a.i - b.i)
    .map((x) => x.s);
}

export interface OdometerJump {
  earlier: string;
  earlierKm: number;
  later: string;
  laterKm: number;
}

// Odometer readings that went down between two checks: a hint, not proof.
export function odometerJumps(car: GarageCar): OdometerJump[] {
  const jumps: OdometerJump[] = [];
  let previous: GarageCheck | null = null;
  for (const c of car.checks) {
    if (c.odometerKm < 0) continue;
    // More than a kilometre back cannot be rounding.
    if (previous && c.odometerKm + 1 < previous.odometerKm) {
      jumps.push({ earlier: previous.when, earlierKm: previous.odometerKm, later: c.when, laterKm: c.odometerKm });
    }
    previous = c;
  }
  return jumps;
}

// Consumption between full tanks: litres per 100 km, -1 if not enough data.
// Classic full-tank method: from the first full tank, add every litre until
// the last full tank and divide by the distance between them.
export function fuelLogConsumption(car: GarageCar): number {
  let first = -1;
  let last = -1;
  car.fuel.forEach((f, i) => {
    if (!f.full || f.odometerKm < 0) return;
    if (first < 0) first = i;
    last = i;
  });
  if (first < 0 || last <= first) return -1;
  const distance = car.fuel[last]!.odometerKm - car.fuel[first]!.odometerKm;
  if (distance < 50) return -1;
  let litres = 0;
  for (let i = first + 1; i <= last; i++) litres += car.fuel[i]!.litres;
  return (litres / distance) * 100;
}

// The whole garage as the JSON file of the Qt version, and back.
export function serialiseGarage(cars: GarageCar[] = garageStore.get().cars): string {
  return JSON.stringify({ version: 2, cars }, null, 4);
}

// A car keeps its last ten scans of all control units.
export const MAX_SCANS = 10;

// The scans of a car and of a backup together: each time once, oldest first,
// and only the last ones, however many the file brings.
function joinScans(mine: GarageScan[], more: GarageScan[]): GarageScan[] {
  const times = new Set(mine.map((s) => s.when));
  return [...mine, ...more.filter((s) => !times.has(s.when))]
    .sort((a, b) => (a.when < b.when ? -1 : a.when > b.when ? 1 : 0))
    .slice(-MAX_SCANS);
}

// Merges by VIN; for a car that exists already, entries are added, nothing
// is removed but scans past the last ten. Returns the number of cars, or
// throws with the parse error.
export function importGarage(text: string): number {
  const doc = JSON.parse(text) as { cars?: Partial<GarageCar>[] };
  const incoming: GarageCar[] = (doc.cars ?? [])
    .filter((c) => typeof c.vin === "string" && c.vin !== "")
    .map((c) => ({
      vin: c.vin ?? "",
      name: c.name ?? "",
      description: c.description ?? "",
      bodyStyle: c.bodyStyle ?? 0,
      note: c.note ?? "",
      firstSeen: c.firstSeen ?? "",
      lastSeen: c.lastSeen ?? "",
      checks: c.checks ?? [],
      trips: c.trips ?? [],
      fuel: c.fuel ?? [],
      services: (c.services ?? []).map((s) => ({ ...s, id: s.id || uuid() })),
      ...(c.scans?.length ? { scans: joinScans([], c.scans) } : {}),
      ...(Array.isArray(c.boards) && c.boards.length ? { boards: c.boards } : {}),
      ...(c.limits?.times?.length ? { limits: joinLimits({ times: [], tests: [] }, c.limits) } : {}),
    }));
  const cars = structuredClone(garageStore.get().cars);
  let count = 0;
  for (const car of incoming) {
    const mine = cars.find((c) => c.vin === car.vin);
    if (!mine) {
      cars.push(car);
      count++;
      continue;
    }
    for (const c of car.checks) if (!mine.checks.some((m) => m.when === c.when)) mine.checks.push(c);
    mine.checks.sort((a, b) => (a.when < b.when ? -1 : a.when > b.when ? 1 : 0));
    for (const tr of car.trips) if (!mine.trips.some((m) => m.start === tr.start)) mine.trips.push(tr);
    for (const f of car.fuel)
      if (!mine.fuel.some((m) => m.date === f.date && Math.abs(m.odometerKm - f.odometerKm) < 0.5)) mine.fuel.push(f);
    for (const s of car.services) if (!mine.services.some((m) => m.id === s.id)) mine.services.push(s);
    if (car.scans) mine.scans = joinScans(mine.scans ?? [], car.scans);
    if (car.limits) mine.limits = joinLimits(mine.limits, car.limits);
    if (car.boards) mine.boards ??= car.boards;
    count++;
  }
  commit(cars);
  return count;
}
