//! "Delete all data" of the settings page: everything Caruspex keeps on this
//! device by itself (docs/cra/requirements.md, Annex I part I 2(m)). Files the
//! user saved somewhere (reports, recordings, the log, a backup of the garage)
//! are theirs and stay. A new file or folder that Caruspex writes by itself
//! belongs into `delete_all`, and into the test below.
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::{ai, garage, kkl_report, problem::queue, settings};

/// Where Caruspex keeps its data.
pub struct Places<'a> {
    pub config_dir: &'a Path,
    pub garage: &'a Path,
    pub crash_reports: Option<&'a Path>,
    /// Reports that wait to be sent and the numbers of the sent ones.
    pub problem_reports: &'a Path,
    /// Copies of the files a phone handed over (Android).
    pub cache: Option<&'a Path>,
}

/// Deletes all of it and returns what could not be deleted, usually because
/// another program holds the file.
pub fn delete_all(places: &Places) -> Vec<PathBuf> {
    let damaged = garage::damaged_copy(places.garage);
    let settings = settings::settings_path(places.config_dir);
    let mut left: Vec<PathBuf> = [
        places.garage.to_path_buf(),
        // write_atomically leaves these when it is interrupted.
        places.garage.with_extension("tmp"),
        garage::seen_copy(&damaged),
        damaged,
        settings.with_extension("tmp"),
        settings,
        places.config_dir.join("window.json"),
        ai::old_key_path(places.config_dir),
        ai::old_key_path(places.config_dir).with_extension("tmp"),
    ]
    .into_iter()
    .filter(|path| !gone(std::fs::remove_file(path)))
    .collect();
    if let Some(dir) = places.crash_reports {
        delete_ours(dir, |name| name.starts_with("crash-"), &mut left);
    }
    let kkl = places.config_dir.join(kkl_report::REPORT_FOLDER);
    delete_ours(&kkl, |name| name.starts_with("kkl-"), &mut left);
    delete_ours(places.problem_reports, queue::is_ours, &mut left);
    if let Some(dir) = places.cache
        && !gone(std::fs::remove_dir_all(dir))
    {
        left.push(dir.to_path_buf());
    }
    left
}

fn gone(result: std::io::Result<()>) -> bool {
    match result {
        Ok(()) => true,
        Err(e) => e.kind() == ErrorKind::NotFound,
    }
}

/// Only our own files, by their name: a file somebody else put
/// into the folder stays, and so does the folder then.
fn delete_ours(dir: &Path, ours: impl Fn(&str) -> bool, left: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if ours(&entry.file_name().to_string_lossy()) && !gone(std::fs::remove_file(entry.path())) {
            left.push(entry.path());
        }
    }
    let _ = std::fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn everything_goes_and_files_of_the_user_stay() {
        let dir = std::env::temp_dir().join(format!("caruspex-wipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (config, data) = (dir.join("config"), dir.join("data"));
        let (crashes, cache) = (data.join("crash-reports"), dir.join("cache"));
        let problems = data.join("problem-reports");
        let garage = data.join("garage.json");
        let places = Places {
            config_dir: &config,
            garage: &garage,
            crash_reports: Some(&crashes),
            problem_reports: &problems,
            cache: Some(&cache),
        };
        // Nothing there yet: nothing to complain about.
        assert!(delete_all(&places).is_empty());

        for name in [
            "garage.json",
            "garage.tmp",
            "garage.json.damaged",
            "garage.json.damaged.seen",
        ] {
            write(&data.join(name));
        }
        write(&crashes.join("crash-20261223-120000.txt"));
        write(&crashes.join("crash-20261222-120000.seen.txt"));
        for name in [
            "settings.json",
            "settings.tmp",
            "window.json",
            "assistant-key.txt",
        ] {
            write(&config.join(name));
        }
        write(&config.join("test-reports/kkl-car-2026-12-23-1.json"));
        write(&config.join("test-reports/kkl-car-2026-12-23-1.txt"));
        for name in [
            "1798034400-1.json",
            "1798034400-2-auto.json",
            "sent.json",
            "part",
        ] {
            write(&problems.join(name));
        }
        write(&cache.join("caruspex-garage.json"));
        // Saved here by the user.
        write(&data.join("golf.pdf"));
        write(&config.join("test-reports/notes.txt"));

        assert!(delete_all(&places).is_empty());
        assert_eq!(files(&data), ["golf.pdf"]);
        assert_eq!(files(&config), ["test-reports"]);
        assert_eq!(files(&config.join("test-reports")), ["notes.txt"]);
        assert!(!cache.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_cannot_be_deleted_is_named() {
        let dir = std::env::temp_dir().join(format!("caruspex-wipe-left-{}", std::process::id()));
        // A folder in place of the file: remove_file refuses it everywhere.
        let garage = dir.join("garage.json");
        std::fs::create_dir_all(&garage).unwrap();
        write(&dir.join("settings.json"));
        let left = delete_all(&Places {
            config_dir: &dir,
            garage: &garage,
            crash_reports: None,
            problem_reports: &dir.join("problem-reports"),
            cache: None,
        });
        assert_eq!(left, [garage]);
        assert!(!dir.join("settings.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
