use std::{collections::BTreeSet, path::PathBuf};

fn main() {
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
    }
}
