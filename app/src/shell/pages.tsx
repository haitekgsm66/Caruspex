// Every page of the sidebar, in the order and sections of
// MainWindow::buildSidebar(). The ids are the names of the --page option.
import type { ComponentType } from "react";
import type { IconName } from "../components/Icon";
import { t } from "../i18n";
import { leaveOut } from "./navGroups";
import { isIos } from "../lib/platform";
import DashboardPage from "../pages/DashboardPage";
import ConnectPage from "../pages/ConnectPage";
import HealthPage from "../pages/HealthPage";
import WhatToDoPage from "../pages/WhatToDoPage";
import AssistantPage from "../pages/AssistantPage";
import UsedCarPage from "../pages/UsedCarPage";
import FaultsPage from "../pages/FaultsPage";
import XrayPage from "../pages/XrayPage";
import ToolsPage from "../pages/ToolsPage";
import MonitorPage from "../pages/MonitorPage";
import ServicePage from "../pages/ServicePage";
import BoardPage from "../pages/BoardPage";
import LivePage from "../pages/LivePage";
import TripPage from "../pages/TripPage";
import PerformancePage from "../pages/PerformancePage";
import TunePage from "../pages/TunePage";
import ComparePage from "../pages/ComparePage";
import BatteryPage from "../pages/BatteryPage";
import EvPage from "../pages/EvPage";
import StatsPage from "../pages/StatsPage";
import EcuPage from "../pages/EcuPage";
import ScanPage from "../pages/ScanPage";
import ThrottlePage from "../pages/ThrottlePage";
import KklToolsPage from "../pages/KklToolsPage";
import KklFirstTestPage from "../pages/KklFirstTestPage";
import BmwPage from "../pages/BmwPage";
import CarPlayPage from "../pages/CarPlayPage";
import VehiclesPage from "../pages/VehiclesPage";
import LexiconPage from "../pages/LexiconPage";
import GlossaryPage from "../pages/GlossaryPage";
import DrivePage from "../pages/DrivePage";
import GaragePage from "../pages/GaragePage";
import AdapterPage from "../pages/AdapterPage";
import SettingsPage from "../pages/SettingsPage";

const MW = "caruspex::MainWindow";
const US = "caruspex::Usability";

export type PageId =
  | "start"
  | "connect"
  | "todo"
  | "assistant"
  | "health"
  | "used-car"
  | "faults"
  | "xray"
  | "tools"
  | "monitor"
  | "service"
  | "live"
  | "board"
  | "drive"
  | "trip"
  | "performance"
  | "tune"
  | "compare"
  | "battery"
  | "ev"
  | "stats"
  | "ecus"
  | "scan"
  | "first-test"
  | "throttle"
  | "kkl"
  | "bmw"
  | "carplay"
  | "vehicles"
  | "lexicon"
  | "glossary"
  | "garage"
  | "adapter"
  | "settings";

export interface PageEntry {
  id: PageId;
  icon: IconName;
  label: () => string;
  // Section heading above the entry, if it starts one.
  section?: () => string;
  // Garage, Adapter and Settings sit below the divider.
  bottom?: boolean;
  // Only in Profi mode; beginners see the everyday pages.
  pro?: boolean;
  // Built when it is opened for the first time, and kept from then on. Only
  // for a page that misses nothing before that: what it shows comes from the
  // stores or from what it started itself. All others are built at start,
  // because they collect while nobody looks at them.
  onDemand?: boolean;
  // Talks over a KKL cable or K+DCAN. iOS lets no app near a USB cable, so
  // the page could never do anything there.
  cable?: boolean;
  // Rarely needed: not in the sidebar while the interface is PLAIN (brand.ts),
  // only in the page search (Ctrl+K) and from buttons on other pages.
  aside?: boolean;
  component: ComponentType;
}

const ALL_PAGES: PageEntry[] = [
  { id: "start", icon: "home", label: () => t(MW, "Start"), component: DashboardPage },
  { id: "connect", icon: "plug", label: () => t(MW, "Verbinden"), component: ConnectPage },
  { id: "todo", icon: "lightbulb", label: () => t(MW, "Was tun?"), section: () => t(MW, "Diagnose"), component: WhatToDoPage, onDemand: true },
  { id: "assistant", icon: "message", label: () => t("caruspex::Assistant", "Assistent"), component: AssistantPage, onDemand: true },
  { id: "health", icon: "heart", label: () => t(MW, "Gesundheitscheck"), component: HealthPage, onDemand: true },
  { id: "used-car", icon: "tag", label: () => t("caruspex::UsedCarPage", "Gebrauchtwagen"), component: UsedCarPage, onDemand: true },
  { id: "faults", icon: "alert", label: () => t(MW, "Fehlerspeicher"), component: FaultsPage },
  { id: "xray", icon: "cube", label: () => t(MW, "Röntgenansicht"), component: XrayPage },
  { id: "live", icon: "activity", label: () => t(MW, "Live-Werte"), section: () => t(MW, "Messen"), component: LivePage, pro: true },
  { id: "board", icon: "gauge", label: () => t("caruspex::BoardPage", "Anzeigetafeln"), component: BoardPage, onDemand: true },
  { id: "drive", icon: "steering", label: () => t(US, "Fahrmodus"), component: DrivePage, onDemand: true, aside: true },
  { id: "trip", icon: "fuel", label: () => t(MW, "Bordcomputer"), component: TripPage, pro: true, aside: true },
  { id: "performance", icon: "timer", label: () => t(MW, "Leistung"), component: PerformancePage, onDemand: true, pro: true, aside: true },
  { id: "tune", icon: "gauge", label: () => t(MW, "Tuning-Simulator"), component: TunePage, onDemand: true, pro: true, aside: true },
  { id: "compare", icon: "route", label: () => t(MW, "Fahrten vergleichen"), component: ComparePage, onDemand: true, pro: true, aside: true },
  { id: "battery", icon: "battery", label: () => t(MW, "Batterie"), component: BatteryPage, onDemand: true },
  { id: "ev", icon: "bolt-circle", label: () => t(MW, "E-Auto-Akku"), component: EvPage, onDemand: true },
  { id: "stats", icon: "chart", label: () => t(MW, "Statistik"), component: StatsPage, pro: true, aside: true },
  { id: "ecus", icon: "cpu", label: () => t(MW, "Alle Steuergeräte"), section: () => t(MW, "Werkstatt"), component: EcuPage, pro: true },
  { id: "tools", icon: "shield", label: () => t(MW, "Prüfen und AU"), component: ToolsPage, pro: true },
  { id: "monitor", icon: "stethoscope", label: () => t(MW, "Bauteilprüfung"), component: MonitorPage, pro: true },
  { id: "service", icon: "wrench", label: () => t("caruspex::ServicePage", "Service"), component: ServicePage, onDemand: true },
  { id: "scan", icon: "cable", label: () => t(MW, "Steuergeräte über KKL"), section: () => t(MW, "Ältere Autos (K-Line)"), component: ScanPage, pro: true, cable: true },
  { id: "first-test", icon: "check-circle", label: () => t(MW, "Erster Test am Auto"), component: KklFirstTestPage, onDemand: true, pro: true, cable: true, aside: true },
  { id: "throttle", icon: "throttle", label: () => t(MW, "Drosselklappe"), component: ThrottlePage, pro: true },
  { id: "kkl", icon: "sliders", label: () => t(MW, "Anpassung und Stellglieder"), component: KklToolsPage, pro: true, cable: true },
  { id: "bmw", icon: "car", label: () => t(MW, "BMW über K-Line"), component: BmwPage, onDemand: true, pro: true, cable: true },
  { id: "carplay", icon: "phone", label: () => t("caruspex::CarPlayPage", "CarPlay nachrüsten"), section: () => t("caruspex::CarPlayPage", "Nachrüsten"), component: CarPlayPage, onDemand: true, pro: true },
  { id: "vehicles", icon: "car", label: () => t(MW, "Fahrzeuge"), section: () => t(MW, "Wissen"), component: VehiclesPage, onDemand: true, pro: true },
  { id: "lexicon", icon: "book", label: () => t(MW, "Fehlercode-Lexikon"), component: LexiconPage, onDemand: true, pro: true },
  { id: "glossary", icon: "help", label: () => t(US, "Glossar"), component: GlossaryPage, onDemand: true, aside: true },
  { id: "garage", icon: "garage", label: () => t(MW, "Garage"), bottom: true, component: GaragePage, onDemand: true },
  { id: "adapter", icon: "cable", label: () => t(MW, "Adapter"), bottom: true, component: AdapterPage, onDemand: true, pro: true },
  { id: "settings", icon: "settings", label: () => t(MW, "Einstellungen"), bottom: true, component: SettingsPage, onDemand: true },
];

export const PAGES: PageEntry[] = isIos ? leaveOut(ALL_PAGES, (p) => p.cable === true) : ALL_PAGES;

export function isPageId(name: string): name is PageId {
  return PAGES.some((p) => p.id === name);
}
