// The professional interfaces (VCI) of the connection page. All of them are
// reached through the J2534 driver of their maker, so the menu only helps to
// find the right driver among the installed ones; every driver stays
// selectable, whatever it calls itself.
import { call, type J2534DeviceRow } from "../../api";
import { translator } from "../../i18n";
import type { CanChoice } from "./shared";

const tr = translator("caruspex::ConnectPage");
const tv = translator("caruspex::Vci");

export interface VciBrand {
  id: string;
  // Names of products, not translated.
  name: string;
  // What the maker calls the program that brings the J2534 driver.
  driver: string;
  // Recognises the driver by its name, maker or file.
  match: RegExp;
}

// GM's MDI 2 is built by Bosch and stands before it.
export const VCI_BRANDS: readonly VciBrand[] = [
  { id: "openport", name: "Tactrix OpenPort 2.0", driver: "OpenPort 2.0 J2534", match: /openport|tactrix|op20pt/i },
  { id: "vxdiag", name: "VXDIAG (VCX Nano, VCX SE, VCX FD)", driver: "VX Manager, PASSTHRU", match: /vxdiag|vcx|allscanner/i },
  { id: "autel", name: "Autel (MaxiFlash, VCMI, XLink)", driver: "Maxi PC Suite, MaxiFlash", match: /autel|maxi ?flash|xlink/i },
  { id: "launch", name: "Launch X-431 SmartLink C", driver: "Launch J2534", match: /launch|smart ?link|smart ?box|x-?431/i },
  { id: "mdi", name: "GM MDI 2", driver: "GM MDI Software", match: /\bMDI ?2?\b|general motors/i },
  { id: "bosch", name: "Bosch (KTS, MTS)", driver: "Bosch J2534 / PassThru", match: /bosch|\bKTS|\bMTS|vetronix/i },
];
// Any other interface with a J2534 driver.
export const OTHER_VCI = "other";

export const brandOf = (d: Pick<J2534DeviceRow, "name" | "vendor" | "library">): string => {
  // The names first: the folder of a driver may carry the name of its builder.
  for (const text of [d.name, d.vendor, d.library]) {
    const brand = VCI_BRANDS.find((b) => b.match.test(text));
    if (brand) return brand.id;
  }
  return OTHER_VCI;
};

export interface VciDriver extends CanChoice {
  brand: string;
}

const BRAND_KEY = "caruspex.connect.vciBrand";
const DLL_KEY = "caruspex.connect.vciDll";

const stored = (key: string): string => {
  try {
    return localStorage.getItem(key) ?? "";
  } catch {
    return "";
  }
};
const store = (key: string, value: string): void => {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Blocked storage: the choice is simply not remembered.
  }
};

export function storedBrand(): string {
  const id = stored(BRAND_KEY);
  return VCI_BRANDS.some((b) => b.id === id) || id === OTHER_VCI ? id : VCI_BRANDS[0]!.id;
}
export const storeBrand = (id: string) => store(BRAND_KEY, id);
export const storeOwnDll = (path: string) => store(DLL_KEY, path);

// The drivers registered in Windows, and the DLL picked by hand, for
// installers that register nothing.
export async function listJ2534(): Promise<J2534DeviceRow[]> {
  const list = (await call("list_j2534_devices").catch(() => [])) ?? [];
  const own = stored(DLL_KEY);
  if (!own || list.some((d) => d.library.toLowerCase() === own.toLowerCase())) return list;
  const file = own.split(/[\\/]/).pop() ?? own;
  return [...list, { name: `${file} (${tv("selbst gewählt")})`, vendor: "", library: own, usable: true, bridged: false }];
}

export function j2534Label(d: J2534DeviceRow): string {
  if (!d.usable) return `${d.name} · ${tr("nur 32-Bit-Treiber")}`;
  return d.bridged ? `${d.name} · ${tr("32-Bit-Treiber über Hilfsprogramm")}` : d.name;
}

export const vciDrivers = (list: J2534DeviceRow[]): VciDriver[] =>
  list.map((d) => ({ label: j2534Label(d), spec: d.usable ? `j2534:${d.library}` : "", brand: brandOf(d) }));

// The driver a brand starts with. None of its own: nothing is chosen, so
// nobody connects through the interface of another maker without noticing.
export const driverFor = (drivers: VciDriver[], brand: string): string =>
  drivers.find((d) => d.spec && d.brand === brand)?.spec ?? "";
