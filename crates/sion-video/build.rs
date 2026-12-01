//! Lien du module video.
//!
//! Deux modes :
//!
//! * partage (defaut en developpement) : les sept bibliotheques FFmpeg du
//!   systeme ou d'un lot preconstruit ; le module garde `RUNPATH=$ORIGIN`
//!   pour resoudre des voisines posees a cote de lui ;
//! * `static-ffmpeg` : FFmpeg 9.0.2 lite compile en statique par
//!   `build-scripts/build-ffmpeg-static.sh`, tiers compris. Le module ne
//!   depend alors plus d'aucune bibliotheque FFmpeg externe.
//!
//! Pourquoi ce build.rs emet les liens : `ffmpeg-sys-next` 9.0.1, avec la
//! feature `static` **et** `FFMPEG_DIR`, prend la branche « Use prebuilt
//! library » de son build.rs et n'emet que les sept `-lav*`/`-lsw*` plus le
//! `-L` du prefixe ; ni les tiers (dav1d, vpx, opus, webp, SVT-AV1, aom,
//! OpenH264), ni `-lm`/`-pthread`/`-lstdc++` ne sont lies.
//!
//! L'ordre compte : rustc place les `cargo:rustc-link-lib` du build script
//! avant l'rlib de `ffmpeg-sys-next`, donc avant les revendications de
//! libavcodec. Un `-lSvtAv1Enc` scanne a ce moment-la ne tire aucun objet et
//! `svt_av1_enc_deinit` reste non defini dans le .so (constate a l'execution :
//! `undefined symbol: svt_av1_enc_deinit`). Les archives sont donc passees
//! dans un `--start-group ... --end-group` en fin de ligne de commande, ou
//! l'ordre n'importe plus, suivies des bibliotheques systeme dynamiques.
use std::path::PathBuf;

/// Prefixe vise : `SION_FFMPEG_STATIC_PREFIX`, sinon `FFMPEG_DIR` (que le
/// script exporte deja pour ffmpeg-sys-next), sinon le cache du script.
fn static_prefix(target_os: &str) -> PathBuf {
    for variable in ["SION_FFMPEG_STATIC_PREFIX", "FFMPEG_DIR"] {
        if let Some(value) = std::env::var_os(variable) {
            if !value.is_empty() {
                return PathBuf::from(value);
            }
        }
    }
    let target = if target_os == "windows" { "win64" } else { "linux64" };
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join(".cache/sion-gpui/ffmpeg-static").join(target).join("prefix")
}

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let windows = target_os == "windows";

    if target_os == "linux" {
        // Optional bundled dependencies live beside this module, not the host.
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
    }

    if std::env::var_os("CARGO_FEATURE_STATIC_FFMPEG").is_none() {
        return;
    }

    println!("cargo:rerun-if-env-changed=SION_FFMPEG_STATIC_PREFIX");
    println!("cargo:rerun-if-env-changed=FFMPEG_DIR");
    let prefix = static_prefix(&target_os);
    let lib_dir = prefix.join("lib");
    let link_file = lib_dir.join("sion-ffmpeg-static.libs");
    println!("cargo:rerun-if-changed={}", link_file.display());
    let Ok(contents) = std::fs::read_to_string(&link_file) else {
        panic!(
            "FFmpeg statique introuvable : {} absent.\n\
             Construire le prefixe puis relancer :\n  \
             build-scripts/build-ffmpeg-static.sh {}",
            link_file.display(),
            if windows { "win64" } else { "linux64" }
        );
    };
    println!("cargo:rustc-link-search=native={}", lib_dir.display());

    // Le prefixe doit contenir les sept archives FFmpeg : sans elles,
    // ffmpeg-sys-next aurait lie un autre FFmpeg que celui du script.
    let ffmpeg_libraries = ["avcodec", "avdevice", "avfilter", "avformat", "avutil", "swresample", "swscale"];
    let mut archives: Vec<PathBuf> = Vec::new();
    for library in ffmpeg_libraries {
        let archive = lib_dir.join(format!("lib{library}.a"));
        if !archive.is_file() {
            panic!("archive FFmpeg absente du prefixe statique : {}", archive.display());
        }
        // Un prefixe reconstruit doit relinker le module : cargo ne surveille
        // que ce que le build script declare.
        println!("cargo:rerun-if-changed={}", archive.display());
        archives.push(archive);
    }

    let mut dynamic: Vec<String> = Vec::new();
    let mut raw_args: Vec<String> = Vec::new();
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((kind, value)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let value = value.trim();
        match kind {
            "static" => {
                let archive = lib_dir.join(format!("lib{value}.a"));
                if !archive.is_file() {
                    panic!("archive tierce absente du prefixe statique : {}", archive.display());
                }
                println!("cargo:rerun-if-changed={}", archive.display());
                archives.push(archive);
            }
            // Le runtime MinGW (libstdc++, libgcc, winpthread, libm, libc) est
            // fourni par les drapeaux du pilote GCC : un `-lstdc++` dynamique
            // ferait importer libstdc++-6.dll, interdit dans la DLL livree.
            "dylib" if windows && windows_runtime_provided(value) => {}
            "dylib" => dynamic.push(value.to_string()),
            "arg" if value.starts_with("-L") => {}
            "arg" => raw_args.push(value.to_string()),
            other => panic!("entree inconnue dans {} : {other}", link_file.display()),
        }
    }

    // Groupe d'archives en fin de ligne : l'ordre de declaration n'importe
    // plus, les references croisees FFmpeg <-> tiers se resolvent.
    println!("cargo:rustc-link-arg=-Wl,--start-group");
    for archive in &archives {
        println!("cargo:rustc-link-arg={}", archive.display());
    }
    println!("cargo:rustc-link-arg=-Wl,--end-group");
    for library in &dynamic {
        println!("cargo:rustc-link-arg=-l{library}");
    }
    for argument in &raw_args {
        println!("cargo:rustc-link-arg={argument}");
    }

    if windows && target_env == "gnu" {
        // Aucune DLL MinGW dans les imports du module : runtime GCC/C++
        // statique, winpthread statique. rustc lie une cdylib avec
        // -nodefaultlibs et le pilote GCC est celui du C : sans ces drapeaux,
        // ni libstdc++ (openh264/aom sont en C++) ni libmingwex
        // (__mingw_vfprintf de dav1d) ni kernel32 (GetThreadGroupAffinity)
        // ne sont lies. L'ordre compte : les bibliotheques d'import systeme
        // viennent APRES les archives statiques qui les referencent (ld ne
        // relit pas une archive deja scannee).
        println!("cargo:rustc-link-arg=-static-libgcc");
        // `-l:libX.a` force l'archive statique : a vec `-lX`, GNU ld prefere
        // `libX.dll.a` (import) meme sous -Bstatic pour les cibles PE, d'ou un
        // import de libwinpthread-1.dll constate.
        //
        // Groupe relu jusqu'a resolution : avec le MinGW « win32 » d'Ubuntu
        // (GCC 13), libstdc++ appelle __gthr_win32_* (libgcc.a) et
        // __emutls_get_address (libgcc_eh.a), et libmingw32 appelle signal()
        // de msvcrt. En liste simple, ces references posees apres
        // -lgcc/-lmsvcrt restaient indefinies ; le MinGW posix d'Arch ne les
        // produisait pas.
        println!("cargo:rustc-link-arg=-Wl,--start-group");
        println!("cargo:rustc-link-arg=-l:libstdc++.a");
        println!("cargo:rustc-link-arg=-l:libwinpthread.a");
        println!("cargo:rustc-link-arg=-lmingwex");
        println!("cargo:rustc-link-arg=-lmsvcrt");
        println!("cargo:rustc-link-arg=-lmingw32");
        println!("cargo:rustc-link-arg=-l:libgcc.a");
        // __emutls_get_address (TLS emule de libstdc++) : libgcc_eh.a chez
        // MinGW, pas libgcc.a (verifie sur le paquet Ubuntu 24.04).
        println!("cargo:rustc-link-arg=-l:libgcc_eh.a");
        println!("cargo:rustc-link-arg=-lkernel32");
        println!("cargo:rustc-link-arg=-luser32");
        println!("cargo:rustc-link-arg=-Wl,--end-group");
    }
}

/// Bibliotheques que le pilote GCC fournit lui-meme sous Windows.
fn windows_runtime_provided(name: &str) -> bool {
    matches!(
        name,
        "stdc++" | "gcc" | "gcc_s" | "gcc_eh" | "winpthread" | "pthread" | "m" | "c" | "mingwex"
            | "mingw32" | "msvcrt"
    )
}
