// Settings that are stored permanently (Settings.h/.cpp).
//
// The Qt version kept them in QSettings: on Windows the registry under
// HKCU\Software\Caruspex\Caruspex, on Linux ~/.config/Caruspex/Caruspex.conf,
// on macOS ~/Library/Preferences/com.caruspex.Caruspex.plist.
// Here they live in settings.json in the app's config folder; on the first
// start the old values are read once and carried over.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    // --- Connection ----------------------------------------------------------
    /// 0 means: try the usual baud rates.
    pub baud_override: i32,
    /// Order in which the protocols are tried. "kline" suits the A2, "can" the A4 B7.
    pub protocol_order: String,
    /// All timeouts are multiplied by this factor. Sluggish clones need more
    /// time, a good cable gets by with less.
    pub timeout_percent: i32,
    /// 0 standard (ATAT1), 1 faster on STN adapters only, 2 always ATAT2.
    pub adaptive_timing: i32,
    /// Last used port, so the selection doesn't start from scratch every time.
    pub last_port: String,
    pub auto_connect: bool,

    // --- Live values ---------------------------------------------------------
    /// Interval between two requests. Zero means: as fast as possible.
    pub poll_interval_ms: i32,
    /// How far back the charts reach.
    pub chart_window_seconds: i32,
    /// Manufacturer values that need the extended diagnostic session (the
    /// soot mass of the Volkswagen group diesels, for example) may switch the
    /// engine control unit into it while they are read, in pro mode only.
    /// Missing in older files means on.
    pub extended_session_values: bool,
    /// Ask for new fault codes every 30 seconds while values are read.
    /// Off until somebody wants it.
    pub watch_faults: bool,
    /// The driving mode reads new warnings aloud. Missing in older files
    /// means on.
    pub speak_warnings: bool,

    // --- Clearing ------------------------------------------------------------
    pub clear_attempts: i32,
    pub confirm_clear: bool,

    // --- K-Line --------------------------------------------------------------
    pub basic_setting_interval_ms: i32,
    pub kkl_ecu_address: i32,

    // --- Log -----------------------------------------------------------------
    pub log_raw: bool,
    pub log_to_file: bool,
    pub log_path: String,

    // --- Window --------------------------------------------------------------
    pub remember_geometry: bool,
    /// Ask GitHub for a newer version at start.
    pub check_updates: bool,
    /// The user answered the question whether to look for updates. Until
    /// then no request goes to GitHub, also on copies updated from versions
    /// before the question existed (the field is missing there).
    pub update_choice_made: bool,
    /// Install a newer version found at start without asking first (the
    /// signature is checked either way).
    pub auto_install_updates: bool,
    /// Send a report by itself when something fails (problem.rs). Off until
    /// somebody wants it.
    pub auto_report: bool,
    /// The offer to switch that on was made, after the first sent report.
    pub auto_report_asked: bool,

    // --- Language ------------------------------------------------------------
    /// "auto" follows the system language, otherwise a language code.
    pub language: String,
    /// "auto" follows the system's light or dark mode, otherwise "dark" or "light".
    pub appearance: String,

    // --- Mode ----------------------------------------------------------------
    /// Profi mode shows every page; beginners see the everyday ones. New
    /// installs start as beginners. A settings file from before the switch
    /// existed belongs to someone who already knew the full interface, so a
    /// missing value means Profi.
    #[serde(default = "pro_mode_for_older_files")]
    pub pro_mode: bool,
    /// The first-start assistant was shown (finished or skipped). A
    /// settings file from before it existed belongs to someone who already
    /// connected once, so a missing value means done.
    #[serde(default = "setup_done_for_older_files")]
    pub setup_done: bool,

    // --- Accessibility ---------------------------------------------------------
    /// Stronger colours and borders, for weak eyes and bright sunlight.
    pub high_contrast: bool,
    /// Size of everything on screen in percent, 100 is normal.
    pub font_scale: i32,

    // --- Retrofit (carplay.rs) -------------------------------------------------
    /// Path to the CarPlay/Android-Auto retrofit tool the user downloaded,
    /// which the CarPlay page launches. Empty until one is chosen.
    #[serde(default)]
    pub carplay_tool_path: String,
}

fn pro_mode_for_older_files() -> bool {
    true
}

fn setup_done_for_older_files() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            baud_override: 0,
            protocol_order: "kline".into(),
            timeout_percent: 100,
            adaptive_timing: 0,
            last_port: String::new(),
            auto_connect: false,
            poll_interval_ms: 20,
            chart_window_seconds: 60,
            extended_session_values: true,
            watch_faults: false,
            speak_warnings: true,
            clear_attempts: 5,
            confirm_clear: true,
            basic_setting_interval_ms: 180,
            kkl_ecu_address: 0x01,
            log_raw: true,
            log_to_file: false,
            log_path: String::new(),
            remember_geometry: true,
            check_updates: true,
            update_choice_made: false,
            auto_install_updates: false,
            auto_report: false,
            auto_report_asked: false,
            language: "auto".into(),
            appearance: "auto".into(),
            pro_mode: false,
            setup_done: false,
            high_contrast: false,
            font_scale: 100,
            carplay_tool_path: String::new(),
        }
    }
}

impl AppSettings {
    /// Values from an older or hand-edited file could be nonsense. Better to
    /// clamp them than to divide by zero later.
    pub fn sanitized(mut self) -> Self {
        self.adaptive_timing = self.adaptive_timing.clamp(0, 2);
        if self.appearance != "dark" && self.appearance != "light" {
            self.appearance = "auto".into();
        }
        if !caruspex_i18n::languages()
            .iter()
            .any(|i| i.code == self.language)
        {
            self.language = "auto".into();
        }
        self.timeout_percent = self.timeout_percent.clamp(25, 500);
        self.poll_interval_ms = self.poll_interval_ms.clamp(0, 5000);
        self.chart_window_seconds = self.chart_window_seconds.clamp(10, 3600);
        self.clear_attempts = self.clear_attempts.clamp(1, 20);
        self.basic_setting_interval_ms = self.basic_setting_interval_ms.clamp(50, 2000);
        self.font_scale = self.font_scale.clamp(80, 160);
        self
    }
}

pub fn settings_path(config_dir: &Path) -> PathBuf {
    config_dir.join("settings.json")
}

/// Reads settings.json; on the very first start the values of the Qt version.
pub fn load_settings(config_dir: &Path) -> AppSettings {
    let path = settings_path(config_dir);
    if let Ok(text) = std::fs::read_to_string(&path) {
        return serde_json::from_str::<AppSettings>(&text)
            .unwrap_or_default()
            .sanitized();
    }
    let values = legacy::read().unwrap_or_default().sanitized();
    // Written right away, so the migration runs once.
    let _ = save_settings(config_dir, &values);
    values
}

pub fn save_settings(config_dir: &Path, values: &AppSettings) -> Result<(), String> {
    std::fs::create_dir_all(config_dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(values).map_err(|e| e.to_string())?;
    write_atomically(&settings_path(config_dir), text.as_bytes())
}

/// Writes to a temporary file first, so a crash mid-write never leaves a
/// broken file behind (QSaveFile).
pub fn write_atomically(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// The QSettings keys of the Qt version: (group, key).
pub mod legacy {
    // The Qt version never ran on a phone: nothing to take over there.
    #![cfg_attr(mobile, allow(dead_code))]
    use super::AppSettings;

    /// A value as QSettings stored it: number, flag or text.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Value {
        /// The Windows registry and the macOS property list store numbers
        /// (and on macOS flags) as such; the Linux file holds everything as
        /// text.
        #[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
        Int(i64),
        Text(String),
    }

    impl Value {
        fn int(&self) -> Option<i32> {
            match self {
                Value::Int(v) => i32::try_from(*v).ok(),
                Value::Text(t) => t.trim().parse().ok(),
            }
        }
        fn flag(&self) -> Option<bool> {
            match self {
                Value::Int(v) => Some(*v != 0),
                Value::Text(t) => match t.trim() {
                    "true" | "1" => Some(true),
                    "false" | "0" => Some(false),
                    _ => None,
                },
            }
        }
        fn text(&self) -> String {
            match self {
                Value::Int(v) => v.to_string(),
                Value::Text(t) => t.clone(),
            }
        }
    }

    /// Builds the settings from a lookup (group "" is the top level).
    pub fn from_lookup(get: impl Fn(&str, &str) -> Option<Value>) -> AppSettings {
        let mut v = AppSettings::default();
        let int = |g: &str, k: &str, d: i32| get(g, k).and_then(|x| x.int()).unwrap_or(d);
        let flag = |g: &str, k: &str, d: bool| get(g, k).and_then(|x| x.flag()).unwrap_or(d);
        let text = |g: &str, k: &str, d: &str| {
            get(g, k).map(|x| x.text()).unwrap_or_else(|| d.to_string())
        };

        v.baud_override = int("verbindung", "baud", v.baud_override);
        v.protocol_order = text("verbindung", "protokoll", &v.protocol_order);
        v.timeout_percent = int("verbindung", "zeitlimit", v.timeout_percent);
        v.adaptive_timing = int("verbindung", "taktung", v.adaptive_timing);
        v.last_port = text("verbindung", "anschluss", &v.last_port);
        v.auto_connect = flag("verbindung", "autoverbinden", v.auto_connect);

        v.poll_interval_ms = int("messwerte", "takt", v.poll_interval_ms);
        v.chart_window_seconds = int("messwerte", "zeitfenster", v.chart_window_seconds);

        v.clear_attempts = int("loeschen", "versuche", v.clear_attempts);
        v.confirm_clear = flag("loeschen", "nachfragen", v.confirm_clear);

        v.basic_setting_interval_ms = int("kline", "takt", v.basic_setting_interval_ms);
        v.kkl_ecu_address = int("kline", "steuergeraet", v.kkl_ecu_address);

        v.log_raw = flag("protokoll", "roh", v.log_raw);
        v.log_to_file = flag("protokoll", "datei", v.log_to_file);
        v.log_path = text("protokoll", "pfad", &v.log_path);

        v.remember_geometry = flag("fenster", "merken", v.remember_geometry);
        v.check_updates = flag("fenster", "updates", v.check_updates);

        v.language = text("", "sprache", &v.language);
        v.appearance = text("", "erscheinungsbild", &v.appearance);
        // Version 0.8 showed every page: whoever comes from there keeps them.
        v.pro_mode = true;
        // ... and has connected before, so no first-start assistant.
        v.setup_done = true;
        v
    }

    /// The old settings, if the Qt version ever stored any on this computer.
    pub fn read() -> Option<AppSettings> {
        platform::read()
    }

    /// Parses the INI file QSettings writes on Linux. Top level keys sit
    /// under [General].
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn parse_ini(text: &str) -> std::collections::HashMap<(String, String), String> {
        let mut out = std::collections::HashMap::new();
        let mut group = String::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                group = line[1..line.len() - 1].to_string();
                if group == "General" {
                    group.clear();
                }
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let mut value = v.trim().to_string();
                if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
                    value = value[1..value.len() - 1]
                        .replace("\\\"", "\"")
                        .replace("\\\\", "\\");
                }
                out.insert((group.clone(), k.trim().to_string()), value);
            }
        }
        out
    }

    /// Parses the property list QSettings writes on macOS (binary or XML).
    /// qsettings_mac.cpp keeps one flat dictionary and joins group and key
    /// with a dot ("verbindung.baud"); a slash or a nested dictionary per
    /// group is read as well. Flags come as booleans, numbers as integers.
    #[cfg(any(target_os = "macos", test))]
    pub fn parse_plist(bytes: &[u8]) -> Option<std::collections::HashMap<(String, String), Value>> {
        fn value(v: &plist::Value) -> Option<Value> {
            match v {
                plist::Value::Boolean(b) => Some(Value::Int(i64::from(*b))),
                plist::Value::Integer(i) => i.as_signed().map(Value::Int),
                plist::Value::Real(r) if r.fract() == 0.0 && r.abs() < 1e15 => {
                    Some(Value::Int(*r as i64))
                }
                plist::Value::Real(r) => Some(Value::Text(r.to_string())),
                plist::Value::String(t) => Some(Value::Text(t.clone())),
                _ => None,
            }
        }
        let root = plist::Value::from_reader(std::io::Cursor::new(bytes)).ok()?;
        let mut out = std::collections::HashMap::new();
        for (name, item) in root.as_dictionary()? {
            if let plist::Value::Dictionary(group) = item {
                for (key, inner) in group {
                    if let Some(v) = value(inner) {
                        out.insert((name.clone(), key.clone()), v);
                    }
                }
                continue;
            }
            let Some(v) = value(item) else { continue };
            let (group, key) = match name.rfind(['.', '/']) {
                Some(at) => (name[..at].to_string(), name[at + 1..].to_string()),
                None => (String::new(), name.clone()),
            };
            out.insert((group, key), v);
        }
        Some(out)
    }

    #[cfg(windows)]
    mod platform {
        use super::{AppSettings, Value, from_lookup};
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, RegType};

        pub fn read() -> Option<AppSettings> {
            let root = RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey("Software\\Caruspex\\Caruspex")
                .ok()?;
            Some(from_lookup(|group, key| {
                let node = if group.is_empty() {
                    root.open_subkey("").ok()?
                } else {
                    root.open_subkey(group).ok()?
                };
                let raw = node.get_raw_value(key).ok()?;
                match raw.vtype {
                    RegType::REG_DWORD => {
                        let b: [u8; 4] = raw.bytes.get(..4)?.try_into().ok()?;
                        Some(Value::Int(i64::from(u32::from_le_bytes(b))))
                    }
                    RegType::REG_QWORD => {
                        let b: [u8; 8] = raw.bytes.get(..8)?.try_into().ok()?;
                        Some(Value::Int(i64::from_le_bytes(b)))
                    }
                    RegType::REG_SZ | RegType::REG_EXPAND_SZ => {
                        node.get_value::<String, _>(key).ok().map(Value::Text)
                    }
                    _ => None,
                }
            }))
        }
    }

    #[cfg(target_os = "linux")]
    mod platform {
        use super::{AppSettings, Value, from_lookup, parse_ini};

        pub fn read() -> Option<AppSettings> {
            let base = std::env::var_os("XDG_CONFIG_HOME")
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
                })?;
            let text = std::fs::read_to_string(base.join("Caruspex").join("Caruspex.conf")).ok()?;
            let map = parse_ini(&text);
            Some(from_lookup(|group, key| {
                map.get(&(group.to_string(), key.to_string()))
                    .cloned()
                    .map(Value::Text)
            }))
        }
    }

    #[cfg(target_os = "macos")]
    mod platform {
        use super::{AppSettings, from_lookup, parse_plist};

        /// QSettings("Caruspex", "Caruspex") on macOS: the organisation
        /// becomes the domain caruspex.com, reversed to com.caruspex, and the
        /// application name is appended (qsettings_mac.cpp, comify).
        pub const DOMAIN: &str = "com.caruspex.Caruspex";

        pub fn read() -> Option<AppSettings> {
            let file = dirs::home_dir()?
                .join("Library")
                .join("Preferences")
                .join(format!("{DOMAIN}.plist"));
            let map = parse_plist(&std::fs::read(file).ok()?)?;
            Some(from_lookup(|group, key| {
                map.get(&(group.to_string(), key.to_string())).cloned()
            }))
        }
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    mod platform {
        use super::AppSettings;

        pub fn read() -> Option<AppSettings> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::legacy::{Value, from_lookup, parse_ini, parse_plist};
    use super::*;

    #[test]
    fn defaults_match_the_interface() {
        let v = serde_json::to_value(AppSettings::default()).unwrap();
        assert_eq!(v["protocolOrder"], "kline");
        assert_eq!(v["pollIntervalMs"], 20);
        assert_eq!(v["checkUpdates"], true);
        assert_eq!(v["autoInstallUpdates"], false);
        assert_eq!(v["autoReport"], false);
        // Missing fields take their default.
        // One that is gone, from an older version, does not get in the way.
        let partial: AppSettings =
            serde_json::from_str(r#"{"basicSettingSession": 133, "pollIntervalMs": 50}"#).unwrap();
        assert_eq!(partial.poll_interval_ms, 50);
        assert_eq!(partial.clear_attempts, 5);
    }

    #[test]
    fn clamps_nonsense() {
        let v = AppSettings {
            timeout_percent: 5,
            poll_interval_ms: -3,
            language: "xx".into(),
            appearance: "pink".into(),
            ..AppSettings::default()
        }
        .sanitized();
        assert_eq!(v.timeout_percent, 25);
        assert_eq!(v.poll_interval_ms, 0);
        assert_eq!(v.language, "auto");
        assert_eq!(v.appearance, "auto");
    }

    #[test]
    fn reads_the_qt_ini_file() {
        let map = parse_ini(
            "[General]\nsprache=fr\nerscheinungsbild=light\n\n[verbindung]\nbaud=38400\nautoverbinden=true\nanschluss=/dev/ttyUSB0\n",
        );
        let v = from_lookup(|g, k| {
            map.get(&(g.to_string(), k.to_string()))
                .cloned()
                .map(Value::Text)
        });
        assert_eq!(v.language, "fr");
        assert_eq!(v.appearance, "light");
        assert_eq!(v.baud_override, 38400);
        assert!(v.auto_connect);
        assert_eq!(v.last_port, "/dev/ttyUSB0");
        assert_eq!(v.clear_attempts, 5);
        // Coming from 0.8: the full interface, as before.
        assert!(v.pro_mode);
    }

    #[test]
    fn new_installs_start_as_beginners_older_files_as_profi() {
        assert!(!AppSettings::default().pro_mode);
        // A settings file written before the switch existed.
        let older: AppSettings = serde_json::from_str(r#"{"language": "de"}"#).unwrap();
        assert!(older.pro_mode);
        let chosen: AppSettings = serde_json::from_str(r#"{"proMode": false}"#).unwrap();
        assert!(!chosen.pro_mode);
        let v = serde_json::to_value(AppSettings::default()).unwrap();
        assert_eq!(v["proMode"], false);
    }

    #[test]
    fn the_assistant_shows_only_on_a_new_install() {
        assert!(!AppSettings::default().setup_done);
        let older: AppSettings = serde_json::from_str(r#"{"language": "de"}"#).unwrap();
        assert!(older.setup_done);
        assert!(!older.high_contrast);
        assert_eq!(older.font_scale, 100);
        let v = serde_json::to_value(AppSettings::default()).unwrap();
        assert_eq!(v["setupDone"], false);
        assert_eq!(v["highContrast"], false);
        assert_eq!(v["fontScale"], 100);
    }

    #[test]
    fn the_font_scale_stays_readable() {
        let small = AppSettings {
            font_scale: 10,
            ..AppSettings::default()
        }
        .sanitized();
        assert_eq!(small.font_scale, 80);
        let huge = AppSettings {
            font_scale: 900,
            ..AppSettings::default()
        }
        .sanitized();
        assert_eq!(huge.font_scale, 160);
    }

    #[test]
    fn reads_the_qt_property_list() {
        // A binary plist as QSettings writes it on macOS.
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/qt-settings-macos.plist"
        ));
        let map = parse_plist(bytes).unwrap();
        assert_eq!(
            map.get(&("verbindung".into(), "baud".into())),
            Some(&Value::Int(38400))
        );
        let v = from_lookup(|g, k| map.get(&(g.to_string(), k.to_string())).cloned());
        assert_eq!(v.language, "fr");
        assert_eq!(v.appearance, "light");
        assert_eq!(v.baud_override, 38400);
        assert_eq!(v.protocol_order, "can");
        assert!(v.auto_connect);
        assert_eq!(v.last_port, "/dev/cu.usbserial-110");
        assert_eq!(v.poll_interval_ms, 50);
        assert!(!v.confirm_clear);
        assert_eq!(v.log_path, "/Users/fahrer/caruspex.log");
        assert!(!v.check_updates);
        // Not in the file: the defaults.
        assert_eq!(v.clear_attempts, 5);
        assert!(v.remember_geometry);
        // Neither a property list nor a dictionary at the top.
        assert!(parse_plist(b"not a plist").is_none());
    }

    #[test]
    fn json_round_trip() {
        let dir = std::env::temp_dir().join(format!("caruspex-settings-{}", std::process::id()));
        let values = AppSettings {
            last_port: "COM7".into(),
            ..AppSettings::default()
        };
        save_settings(&dir, &values).unwrap();
        assert_eq!(load_settings(&dir), values);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
