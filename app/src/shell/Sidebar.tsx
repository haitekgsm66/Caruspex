// The sidebar of MainWindow: entries with icon, text and an optional badge,
// grouped into sections that fold, the garage, adapter and settings below a divider.
// Collapses to icons only.
import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { call } from "../api";
import { PLAIN, WEBSITE, WHATSAPP } from "../brand";
import { Icon, type IconName } from "../components/Icon";
import { t } from "../i18n";
import { ACCESS } from "../lib/access";
import { useAllFaults } from "../state/allFaults";
import { useProMode, useSession } from "../state/session";
import { navigate, useCurrentPage } from "./nav";
import { navGroups, readFolded, toggleFolded } from "./navGroups";
import { PAGES, type PageEntry } from "./pages";

function Badge({ text, tone }: { text: string; tone: string }) {
  return (
    <span className="nav-badge" style={{ "--tone": tone } as CSSProperties}>
      {text}
    </span>
  );
}

function NavEntry({
  entry,
  active,
  compact,
  badge,
  onNavigate,
}: {
  entry: PageEntry;
  active: boolean;
  compact: boolean;
  badge?: { text: string; tone: string };
  onNavigate?: () => void;
}) {
  const label = entry.label();
  return (
    <button
      type="button"
      className={`nav-button${active ? " active" : ""}`}
      onClick={() => {
        navigate(entry.id);
        onNavigate?.();
      }}
      title={compact ? label : undefined}
      aria-label={compact ? label : undefined}
      aria-current={active ? "page" : undefined}
    >
      <span className="nav-indicator" />
      <Icon name={entry.icon} size={18} className="nav-icon" />
      <span className="nav-text">{label}</span>
      {badge ? compact ? <span className="nav-dot" style={{ "--tone": badge.tone } as CSSProperties} /> : <Badge {...badge} /> : null}
    </button>
  );
}

// A way out of the app, in the look of the entries above it.
function LinkEntry({ icon, label, title, url, compact }: { icon: IconName; label: string; title: string; url: string; compact: boolean }) {
  return (
    <button type="button" className="nav-button" title={title} aria-label={compact ? label : undefined} onClick={() => void call("open_url", { url })}>
      <span className="nav-indicator" />
      <Icon name={icon} size={18} className="nav-icon" />
      <span className="nav-text">{label}</span>
    </button>
  );
}

// menuOpen: at phone width the sidebar is a menu over the page (shell.css),
// shown while this is set; onNavigate closes it after a choice.
export function Sidebar({ compact, menuOpen = false, onNavigate }: { compact: boolean; menuOpen?: boolean; onNavigate?: () => void }) {
  const page = useCurrentPage();
  const connected = useSession((s) => s.connected);
  const all = useAllFaults().length;
  const faults = connected ? all : 0;
  const due = useSession((s) => s.servicesDue);

  const badgeFor = (entry: PageEntry) => {
    if (entry.id === "faults" && faults > 0) return { text: String(faults), tone: "var(--bad)" };
    if (entry.id === "garage" && due > 0) return { text: String(due), tone: "var(--warn)" };
    return undefined;
  };

  // Keeps the active entry in view, e.g. after a jump to a page further down.
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector(".nav-button.active")?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [page]);

  // Beginners see the everyday pages only.
  const pro = useProMode();
  // A page put aside shows while it is open, so it is clear where one is.
  const shown = (p: PageEntry) => (pro || !p.pro) && (!PLAIN || !p.aside || p.id === page);
  const groups = navGroups(PAGES, shown);
  const [folded, setFolded] = useState(readFolded);
  const bottom = PAGES.filter((p) => p.bottom && shown(p));

  // Arrow keys walk the entries, Home and End jump to the first and last,
  // like a menu; Tab still leaves the sidebar for the page.
  const onKey = (e: KeyboardEvent<HTMLElement>) => {
    const keys = ["ArrowDown", "ArrowUp", "Home", "End"];
    if (!keys.includes(e.key)) return;
    const buttons = Array.from(e.currentTarget.querySelectorAll<HTMLButtonElement>(".nav-section, .nav-button")).filter((b) => b.offsetParent !== null);
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0 || buttons.length === 0) return;
    e.preventDefault();
    const next =
      e.key === "Home" ? 0 : e.key === "End" ? buttons.length - 1 : (at + (e.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
    buttons[next]!.focus();
  };

  return (
    <nav
      className={`sidebar${compact ? " compact" : ""}${menuOpen ? " menu-open" : ""}`}
      aria-label={t(ACCESS, "Seiten")}
      onKeyDown={(e) => {
        if (e.key === "Escape") onNavigate?.();
        onKey(e);
      }}
    >
      <div className="sidebar-scroll" ref={list}>
        {groups.map(({ key, heading, entries }) => {
          const closed = folded.includes(key);
          // A badge does not disappear with its entry.
          const hidden = closed ? entries.map((entry) => entry.id !== page && badgeFor(entry)).find(Boolean) : undefined;
          return (
            <div key={key} className={`nav-group${closed ? " closed" : ""}`}>
              {heading ? (
                <button type="button" className="nav-section" aria-expanded={!closed} onClick={() => setFolded((now) => toggleFolded(now, key))}>
                  <span className="nav-section-text">{heading()}</span>
                  {hidden ? <Badge {...hidden} /> : null}
                  <Icon name="chevron-down" size={14} className="nav-section-arrow" />
                </button>
              ) : null}
              {entries.map((entry) => (
                <NavEntry
                  key={entry.id}
                  entry={entry}
                  active={page === entry.id}
                  compact={compact}
                  badge={badgeFor(entry)}
                  onNavigate={onNavigate}
                />
              ))}
            </div>
          );
        })}
      </div>
      <div className="sidebar-divider" />
      <div className="sidebar-bottom">
        {bottom.map((entry) => (
          <NavEntry key={entry.id} entry={entry} active={page === entry.id} compact={compact} badge={badgeFor(entry)} onNavigate={onNavigate} />
        ))}
        <LinkEntry icon="phone" label="WhatsApp" title={WHATSAPP.label} url={WHATSAPP.url} compact={compact} />
        <LinkEntry icon="globe" label={WEBSITE.label} title={WEBSITE.url} url={WEBSITE.url} compact={compact} />
      </div>
    </nav>
  );
}
