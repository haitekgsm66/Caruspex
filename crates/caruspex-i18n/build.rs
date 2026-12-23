//! Joins translations/source/core_*.json (id, de, en) with
//! translations/<code>/core_*.json (id -> text) into one catalog per language,
//! keyed by the English text. The same files the Qt version used; nothing is
//! translated twice.
//!
//! The English texts are written once, sorted, to OUT_DIR/core_en.bin, and
//! each catalog to OUT_DIR/core_<code>.bin with only the translations in the
//! same order (an empty one where a translation is missing). Every text is
//! ended by a zero byte and every file packed with deflate. The program
//! carries the packed files and unpacks only the English texts and the
//! catalog of the language in use, the first time a text of it is asked for
//! (see `catalog` in lib.rs). OUT_DIR/catalogs.rs lists them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const CODES: [&str; 16] = [
    "es", "fr", "pt", "it", "nl", "pl", "cs", "ru", "uk", "tr", "ar", "zh", "ja", "ko", "hi", "id",
];

fn json_files(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with(prefix) && name.ends_with(".json")
        })
        .collect();
    out.sort();
    out
}

/// Writes `texts` to OUT_DIR/core_<code>.bin, each ended by a zero byte and
/// all packed together, and returns the `Packed` literal for catalogs.rs.
fn pack<'a>(out_dir: &Path, code: &str, texts: impl Iterator<Item = &'a str>) -> String {
    let mut raw = Vec::new();
    for text in texts {
        assert!(
            !text.contains('\0'),
            "{code}: a text with a zero byte: {text}"
        );
        raw.extend_from_slice(text.as_bytes());
        raw.push(0);
    }
    let name = format!("core_{code}.bin");
    let packed = miniz_oxide::deflate::compress_to_vec(&raw, 10);
    fs::write(out_dir.join(&name), packed).unwrap();
    format!(
        "Packed {{ len: {}, bytes: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name}\")) }}",
        raw.len()
    )
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../translations");
    println!("cargo:rerun-if-changed={}", root.display());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    // The name every text shows instead of "Caruspex" (`branded` in lib.rs).
    let brand = root.join("../brand.json");
    println!("cargo:rerun-if-changed={}", brand.display());
    let brand: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&brand).unwrap()).unwrap();
    println!(
        "cargo:rustc-env=BRAND_NAME={}",
        brand["name"].as_str().expect("brand.json has a name")
    );

    let mut en_by_id: BTreeMap<String, String> = BTreeMap::new();
    for file in json_files(&root.join("source"), "core_") {
        let items: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        for item in items.as_array().expect("source file is a list") {
            let id = item["id"].as_str().unwrap().to_string();
            let en = item["en"].as_str().unwrap_or("").to_string();
            if !en.is_empty() {
                en_by_id.insert(id, en);
            }
        }
    }

    // Sorted, so the files are the same on every build and alike texts stand
    // next to each other, which packs better.
    let english: BTreeSet<&str> = en_by_id.values().map(String::as_str).collect();
    // lib.rs numbers the texts in 16 bits and keeps one number for "none".
    assert!(english.len() < usize::from(u16::MAX), "too many texts");
    let mut list = format!(
        "const TEXTS: usize = {};\nstatic ENGLISH: Packed = {};\nstatic PACKED: [(&str, Packed); {}] = [\n",
        english.len(),
        pack(&out_dir, "en", english.iter().copied()),
        CODES.len()
    );
    for code in CODES {
        let mut map: BTreeMap<&str, String> = BTreeMap::new();
        for file in json_files(&root.join(code), "core_") {
            let texts: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
            for (id, text) in texts.as_object().expect("language file is an object") {
                if let (Some(en), Some(text)) = (en_by_id.get(id), text.as_str())
                    && !text.is_empty()
                {
                    map.insert(en.as_str(), text.to_string());
                }
            }
        }
        // "Caruspex'in" takes other vowels after another name.
        if code == "tr" {
            for text in map.values_mut() {
                for end in ["in", "i", "te"] {
                    let own = brand["turkishEndings"][end].as_str().unwrap();
                    *text = text.replace(&format!("Caruspex'{end} "), &format!("Caruspex'{own} "));
                }
            }
        }
        let texts = english
            .iter()
            .map(|en| map.get(en).map(String::as_str).unwrap_or(""));
        list += &format!("    (\"{code}\", {}),\n", pack(&out_dir, code, texts));
    }
    list += "];\n";
    fs::write(out_dir.join("catalogs.rs"), list).unwrap();
}
