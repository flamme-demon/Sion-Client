use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    configure_gifs();
    println!("cargo:rerun-if-changed=build.rs");
    let profile = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"))
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == "build"))
        .and_then(|path| path.parent())
        .expect("dossier du profil Cargo")
        .to_owned();
    let destination = profile.join("sion-gpui-libs");
    let mut directories = BTreeSet::new();
    for name in ["LIB_DIR", "RUNTIME_DIR", "MODULE_DIR", "BIN_DIR"] {
        let variable = format!("DEP_SION_ASR_{name}");
        println!("cargo:rerun-if-env-changed={variable}");
        if let Some(value) = std::env::var_os(variable) {
            directories.insert(PathBuf::from(value));
        }
    }
    for directory in directories {
        if !directory.is_dir() {
            continue;
        }
        std::fs::create_dir_all(&destination).expect("dossier des bibliothèques ASR");
        for entry in std::fs::read_dir(directory)
            .expect("bibliothèques ASR compilées")
            .flatten()
        {
            let name = entry.file_name();
            let is_library = name.to_str().is_some_and(|name| {
                name.contains(".so") || name.ends_with(".dll") || name.ends_with(".dylib")
            });
            if is_library && entry.path().is_file() {
                let temporary = destination.join(format!(
                    ".{}-{}.tmp",
                    name.to_string_lossy(),
                    std::process::id()
                ));
                std::fs::copy(entry.path(), &temporary).expect("copie des bibliothèques ASR");
                std::fs::rename(temporary, destination.join(name))
                    .expect("installation atomique de la bibliothèque ASR");
            }
        }
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!(
            "cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN/sion-gpui-libs:$ORIGIN/../sion-gpui-libs"
        );
        // Partage d'écran : libwebrtc laisse son contexte EGL courant sur le fil
        // PipeWire et détruit son périphérique GBM sans terminer l'affichage
        // bâti dessus. Ces deux appels passent par `capture_egl` (voir son en-tête).
        if std::env::var_os("CARGO_FEATURE_NATIVE_VOICE").is_some() {
            println!("cargo:rustc-link-arg=-Wl,--wrap=pw_stream_queue_buffer");
            println!("cargo:rustc-link-arg=-Wl,--wrap=gbm_device_destroy");
        }
        // Relocations relatives compactées (DT_RELR) : la table que le chargeur
        // lit entière au lancement passe de 8,4 Mo à quelques centaines de Ko.
        // Demande glibc ≥ 2.36 ; le binaire construit sur Ubuntu 24.04 exige
        // déjà 2.39.
        println!("cargo:rustc-link-arg=-Wl,-z,pack-relative-relocs");
    }
}

fn assignment(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()?.lines().find_map(|line| {
        let line = line.trim().strip_prefix("export ").unwrap_or(line.trim());
        let (name, value) = line.split_once('=')?;
        if name.trim() != "VITE_KLIPY_API_KEY" {
            return None;
        }
        let value = value.trim();
        let value = if let Some(quote) = value.chars().next().filter(|c| matches!(c, '\'' | '"')) {
            value[1..].split(quote).next().unwrap_or("").to_owned()
        } else {
            value.split(" #").next().unwrap_or("").trim().to_owned()
        };
        (!value.is_empty()).then_some(value)
    })
}

fn configure_gifs() {
    println!("cargo:rerun-if-env-changed=VITE_KLIPY_API_KEY");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let paths = [root.join(".env.local"), root.join(".env")];
    for path in &paths {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let key = env::var("VITE_KLIPY_API_KEY")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| paths.iter().find_map(|p| assignment(p)))
        .unwrap_or_default();
    // This key is public in Sion's shipped frontend too. Keep it out of
    // diagnostics and request errors, which can otherwise contain the URL.
    println!("cargo:rustc-env=SION_GPUI_KLIPY_KEY={}", key.trim());
}
