//! Lecture du localStorage des WebView du client Tauri, sur une copie.
//!
//! - Linux/macOS (WebKitGTK) : SQLite `tauri_localhost_0.localstorage`,
//!   table `ItemTable(key TEXT, value BLOB)` ; les valeurs sont de l'UTF-16LE
//!   sans préfixe.
//! - Windows (WebView2) : LevelDB
//!   `…\EBWebView\Default\Local Storage\leveldb`. Les clés ont la forme
//!   `_<origine>\0\x01<clé>` (les anciennes versions utilisent `\0` seul), et
//!   les valeurs commencent par `0x00` (UTF-16LE) ou `0x01` (Latin-1).
//!
//! Aucune valeur de secret n'est lue : les clés d'authentification sont
//! écartées avant tout accès à leur valeur. Sur LevelDB, l'itérateur fournit
//! la valeur avec la clé ; elle est ignorée sans être décodée ni conservée.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusty_leveldb::LdbIterator;

use super::TauriProfile;

/// Clés dont la valeur ne doit jamais être lue ni journalisée.
pub const SECRET_PREFIXES: [&str; 1] = ["sion_auth_credentials"];

pub fn is_secret_key(key: &str) -> bool {
    SECRET_PREFIXES.iter().any(|prefix| key.starts_with(prefix))
}

/// Lit tous les couples clé/valeur utiles du localStorage Tauri.
///
/// Le dossier webview est détecté par son contenu : un fichier `CURRENT`
/// désigne LevelDB, un fichier `*.localstorage` désigne WebKitGTK.
pub fn read_local_storage(profile: &TauriProfile) -> Result<BTreeMap<String, String>> {
    if profile.webview_dir.join("CURRENT").is_file()
        || profile
            .webview_dir
            .read_dir()
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "ldb" || extension == "log")
            })
    {
        return read_leveldb_dir(&profile.webview_dir);
    }
    read_webkit_dir(&profile.webview_dir)
}

fn read_webkit_dir(directory: &Path) -> Result<BTreeMap<String, String>> {
    let base = choisir_base_webkit(directory).with_context(|| {
        format!(
            "localStorage WebKitGTK introuvable dans {}",
            directory.display()
        )
    })?;
    let temporaire = tempfile::tempdir().context("copie du localStorage WebKitGTK")?;
    let copie = temporaire
        .path()
        .join(base.file_name().unwrap_or_default());
    std::fs::copy(&base, &copie)
        .with_context(|| format!("copie de {}", base.display()))?;
    for suffixe in ["-wal", "-shm"] {
        let source = PathBuf::from(format!("{}{suffixe}", base.display()));
        if source.is_file() {
            let destination = PathBuf::from(format!("{}{suffixe}", copie.display()));
            std::fs::copy(&source, &destination)
                .with_context(|| format!("copie de {}", source.display()))?;
        }
    }
    lire_sqlite(&copie)
}

fn choisir_base_webkit(directory: &Path) -> Option<PathBuf> {
    let mut bases: Vec<PathBuf> = std::fs::read_dir(directory)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "localstorage")
        })
        .collect();
    bases.sort();
    bases
        .iter()
        .find(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("tauri_localhost_"))
        })
        .or_else(|| bases.first())
        .cloned()
}

fn lire_sqlite(path: &Path) -> Result<BTreeMap<String, String>> {
    // Ouvert en lecture-écriture SUR LA COPIE : SQLite doit pouvoir rejouer le
    // WAL et recréer le -shm. Aucune écriture n'est demandée par notre code.
    let connection = rusqlite::Connection::open(path)
        .with_context(|| format!("ouverture SQLite {}", path.display()))?;
    let mut keys = connection
        .prepare("SELECT key FROM ItemTable ORDER BY key")
        .context("table ItemTable du localStorage WebKitGTK")?;
    let noms: Vec<String> = keys
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(keys);
    let mut values = BTreeMap::new();
    for key in noms {
        if is_secret_key(&key) {
            continue;
        }
        let value: Vec<u8> = connection.query_row(
            "SELECT value FROM ItemTable WHERE key = ?1",
            [&key],
            |row| row.get(0),
        )?;
        values.insert(key, decode_webkit_value(&value));
    }
    Ok(values)
}

/// WebKitGTK stocke l'UTF-16LE brut. Un BOM éventuel est retiré.
pub fn decode_webkit_value(value: &[u8]) -> String {
    let value = value.strip_prefix(&[0xff, 0xfe]).unwrap_or(value);
    if value.len().is_multiple_of(2) {
        let (pairs, rest) = value.as_chunks::<2>();
        if rest.is_empty() {
            let units: Vec<u16> = pairs
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            if let Ok(text) = String::from_utf16(&units) {
                return text;
            }
        }
    }
    String::from_utf8_lossy(value).into_owned()
}

fn read_leveldb_dir(directory: &Path) -> Result<BTreeMap<String, String>> {
    let temporaire = tempfile::tempdir().context("copie du LevelDB WebView2")?;
    copier_dossier(directory, temporaire.path())?;
    let options = rusty_leveldb::Options {
        create_if_missing: false,
        ..Default::default()
    };
    let mut database = rusty_leveldb::DB::open(temporaire.path(), options)
        .with_context(|| format!("ouverture LevelDB {}", directory.display()))?;
    let mut iterator = database
        .new_iter()
        .context("itérateur du LevelDB WebView2")?;
    let mut values = BTreeMap::new();
    while let Some((key, value)) = iterator.next() {
        let Some((origin, script_key)) = parse_storage_key(&key) else {
            continue;
        };
        if !origine_tauri(&origin) || is_secret_key(&script_key) {
            continue;
        }
        // La valeur n'est décodée qu'après le filtre de secret.
        values.insert(script_key, decode_leveldb_value(&value));
    }
    Ok(values)
}

fn copier_dossier(source: &Path, destination: &Path) -> Result<()> {
    for entry in std::fs::read_dir(source)
        .with_context(|| format!("lecture de {}", source.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if !metadata.is_file() {
            continue;
        }
        std::fs::copy(&path, destination.join(entry.file_name()))
            .with_context(|| format!("copie de {}", path.display()))?;
    }
    Ok(())
}

fn origine_tauri(origin: &str) -> bool {
    matches!(
        origin,
        "http://tauri.localhost" | "https://tauri.localhost" | "tauri://localhost"
    )
}

/// `_<origine>\0\x01<clé>` (Chromium récent) ou `_<origine>\0<clé>`.
pub fn parse_storage_key(key: &[u8]) -> Option<(String, String)> {
    let body = key.strip_prefix(b"_")?;
    let separator = body.iter().position(|byte| *byte == 0)?;
    let origin = std::str::from_utf8(&body[..separator]).ok()?.to_owned();
    let mut script = &body[separator + 1..];
    if script.first().is_some_and(|byte| *byte == 0 || *byte == 1) && script.len() > 1 {
        script = &script[1..];
    }
    let script = std::str::from_utf8(script).ok()?.to_owned();
    Some((origin, script))
}

/// `0x00` = UTF-16LE, `0x01` = Latin-1. Les versions récentes de Chromium
/// écrivent parfois de l'UTF-8 derrière l'un ou l'autre préfixe : on retombe
/// sur UTF-8 quand la lecture annoncée produit un texte invalide.
pub fn decode_leveldb_value(value: &[u8]) -> String {
    let Some((&prefix, body)) = value.split_first() else {
        return String::new();
    };
    match prefix {
        0 => {
            if body.len().is_multiple_of(2) {
                let (pairs, rest) = body.as_chunks::<2>();
                if rest.is_empty() {
                    let units: Vec<u16> = pairs
                        .iter()
                        .map(|pair| u16::from_le_bytes(*pair))
                        .collect();
                    if let Ok(text) = String::from_utf16(&units) {
                        return text;
                    }
                }
            }
            String::from_utf8_lossy(body).into_owned()
        }
        1 => {
            // Latin-1 stricte, comme le plan. UTF-8 valide avec des octets
            // hauts est préféré quand Chromium a changé d'encodage.
            if body.iter().any(|byte| *byte >= 0x80)
                && let Ok(text) = std::str::from_utf8(body)
            {
                return text.to_owned();
            }
            body.iter().map(|byte| char::from(*byte)).collect()
        }
        _ => String::from_utf8_lossy(value).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .flat_map(|unit| unit.to_le_bytes())
            .collect()
    }

    #[test]
    fn webkit_values_are_utf16le_without_prefix() {
        assert_eq!(
            decode_webkit_value(&utf16(r#"{"state":{}}"#)),
            r#"{"state":{}}"#
        );
        assert_eq!(decode_webkit_value(b"plain"), "plain");
    }

    #[test]
    fn chromium_keys_accept_both_separators_and_origins() {
        let (origin, key) =
            parse_storage_key(b"_https://tauri.localhost\0\x01sion-settings").unwrap();
        assert_eq!(origin, "https://tauri.localhost");
        assert_eq!(key, "sion-settings");
        let (origin, key) = parse_storage_key(b"_http://tauri.localhost\0sion-theme").unwrap();
        assert_eq!(origin, "http://tauri.localhost");
        assert_eq!(key, "sion-theme");
        assert!(parse_storage_key(b"META:http://tauri.localhost").is_none());
    }

    #[test]
    fn chromium_values_decode_utf16_and_latin1() {
        let mut utf16_value = vec![0x00];
        utf16_value.extend_from_slice(&utf16("éclair"));
        assert_eq!(decode_leveldb_value(&utf16_value), "éclair");
        assert_eq!(decode_leveldb_value(&[0x01, b'f', b'r']), "fr");
        assert_eq!(
            decode_leveldb_value(&[0x01, 0xc3, 0xa9]),
            "é",
            "UTF-8 derrière le préfixe Latin-1"
        );
    }

    #[test]
    fn secret_values_are_filtered_before_decoding() {
        assert!(is_secret_key("sion_auth_credentials_rust"));
        assert!(!is_secret_key("sion-settings"));
    }

    #[test]
    fn generated_leveldb_fixture_is_read_without_touching_the_source() {
        let source = tempfile::tempdir().unwrap();
        let options = rusty_leveldb::Options {
            create_if_missing: true,
            ..Default::default()
        };
        let mut db = rusty_leveldb::DB::open(source.path(), options).unwrap();
        let mut settings = vec![0x00];
        settings.extend_from_slice(&utf16(r#"{"state":{"language":"fr"},"version":2}"#));
        db.put(
            b"_https://tauri.localhost\0\x01sion-settings",
            &settings,
        )
        .unwrap();
        // Le secret ne doit jamais ressortir.
        let mut secret = vec![0x00];
        secret.extend_from_slice(&utf16("jeton-secret"));
        db.put(
            b"_https://tauri.localhost\0\x01sion_auth_credentials_rust",
            &secret,
        )
        .unwrap();
        db.flush().unwrap();
        drop(db);

        let profile = TauriProfile::new(source.path().into(), source.path().into());
        let values = read_local_storage(&profile).unwrap();
        assert_eq!(
            values["sion-settings"],
            r#"{"state":{"language":"fr"},"version":2}"#
        );
        assert!(!values.keys().any(|key| is_secret_key(key)));
        assert!(
            source.path().join("CURRENT").is_file(),
            "la source ne doit pas avoir été déplacée"
        );
    }

    #[test]
    fn generated_webkit_fixture_is_read_on_a_copy() {
        let source = tempfile::tempdir().unwrap();
        let database = source
            .path()
            .join("tauri_localhost_0.localstorage");
        {
            let connection = rusqlite::Connection::open(&database).unwrap();
            connection
                .execute(
                    "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB)",
                    [],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)",
                    rusqlite::params!["sion-theme", utf16(r#"{"state":{}}"#)],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO ItemTable (key, value) VALUES (?1, ?2)",
                    rusqlite::params!["sion_auth_credentials_rust", utf16("secret")],
                )
                .unwrap();
        }
        let profile = TauriProfile::new(source.path().into(), source.path().into());
        let values = read_local_storage(&profile).unwrap();
        assert_eq!(values["sion-theme"], r#"{"state":{}}"#);
        assert!(!values.contains_key("sion_auth_credentials_rust"));
        assert!(!std::fs::read(&database).unwrap().is_empty());
    }

    /// Vérification sur une COPIE du profil réel (jamais le profil lui-même).
    /// N'affiche que des noms de clés, jamais une valeur.
    #[test]
    fn real_profile_copy_reads_key_names_only() {
        let (Ok(data), Ok(webview)) = (
            std::env::var("SION_TEST_TAURI_DATA"),
            std::env::var("SION_TEST_TAURI_WEBVIEW"),
        ) else {
            return;
        };
        let profile = TauriProfile::new(data.into(), webview.into());
        let values = read_local_storage(&profile).expect("lecture de la copie Tauri");
        let mut names: Vec<&str> = values.keys().map(String::as_str).collect();
        names.sort_unstable();
        println!(
            "tauri_import: {} clé(s) lue(s) : {}",
            names.len(),
            names.join(",")
        );
        assert!(!values.is_empty());
        assert!(!names.iter().any(|name| is_secret_key(name)));
    }
}
