//! Links the video module.
//!
//! Two modes:
//!
//! * shared (default in development): the seven FFmpeg libraries of the system
//!   or of a prebuilt set; the module keeps `RUNPATH=$ORIGIN` to find libraries
//!   placed next to it;
//! * `static-ffmpeg`: FFmpeg 9.0.2 lite built statically by
//!   `build-scripts/build-ffmpeg-static.sh`, third parties included. The module
//!   then depends on no external FFmpeg library.
//!
//! Why this script emits the links: `ffmpeg-sys-next` 9.0.1, with the `static`
//! feature **and** `FFMPEG_DIR`, takes the "Use prebuilt library" branch of its
//! build.rs and only emits the seven `-lav*`/`-lsw*` and the `-L` of the
//! prefix; neither the third parties (dav1d, vpx, opus, webp, SVT-AV1, aom,
//! OpenH264) nor `-lm`/`-pthread`/`-lstdc++` are linked.
//!
//! The order matters: rustc places the `cargo:rustc-link-lib` of the build
//! script before the rlib of `ffmpeg-sys-next`, so before libavcodec asks for
//! anything. A `-lSvtAv1Enc` scanned at that point pulls no object and
//! `svt_av1_enc_deinit` stays undefined in the .so. The archives are therefore
//! passed in a `--start-group ... --end-group` at the end of the command line,
//! where the order no longer matters, followed by the dynamic system libraries.
use std::path::PathBuf;

/// Prefix: `SION_FFMPEG_STATIC_PREFIX`, else `FFMPEG_DIR` (already exported by
/// the script for ffmpeg-sys-next), else the cache of the script.
fn static_prefix(target_os: &str) -> PathBuf {
    for variable in ["SION_FFMPEG_STATIC_PREFIX", "FFMPEG_DIR"] {
        if let Some(value) = std::env::var_os(variable)
            && !value.is_empty() {
                return PathBuf::from(value);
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

    // The prefix must hold the seven FFmpeg archives; otherwise ffmpeg-sys-next
    // would have linked another FFmpeg.
    let ffmpeg_libraries = ["avcodec", "avdevice", "avfilter", "avformat", "avutil", "swresample", "swscale"];
    let mut archives: Vec<PathBuf> = Vec::new();
    for library in ffmpeg_libraries {
        let archive = lib_dir.join(format!("lib{library}.a"));
        if !archive.is_file() {
            panic!("archive FFmpeg absente du prefixe statique : {}", archive.display());
        }
        // A rebuilt prefix must relink the module: cargo only watches what the
        // build script declares.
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
            // The MinGW runtime (libstdc++, libgcc, winpthread, libm, libc)
            // comes from the flags of the GCC driver: a dynamic `-lstdc++`
            // would import libstdc++-6.dll, forbidden in the shipped DLL.
            "dylib" if windows && windows_runtime_provided(value) => {}
            "dylib" => dynamic.push(value.to_string()),
            "arg" if value.starts_with("-L") => {}
            "arg" => raw_args.push(value.to_string()),
            other => panic!("entree inconnue dans {} : {other}", link_file.display()),
        }
    }

    // For Windows, only the module gets these arguments: the smoke example, which
    // does not link FFmpeg, crashed at startup on a real Windows (not on Wine)
    // with this second copy of the MinGW runtime.
    let link_arg = if windows { "cargo:rustc-link-arg-cdylib" } else { "cargo:rustc-link-arg" };

    // Group of archives at the end of the line: FFmpeg and its third parties
    // refer to each other in both directions.
    println!("{link_arg}=-Wl,--start-group");
    for archive in &archives {
        println!("{link_arg}={}", archive.display());
    }
    println!("{link_arg}=-Wl,--end-group");
    for library in &dynamic {
        println!("{link_arg}=-l{library}");
    }
    for argument in &raw_args {
        println!("{link_arg}={argument}");
    }

    if windows && target_env == "gnu" {
        // No MinGW DLL in the imports of the module: static GCC/C++ and
        // winpthread runtimes. rustc links a cdylib with -nodefaultlibs and the
        // GCC driver is the C one: without these flags, neither libstdc++
        // (openh264/aom are C++) nor libmingwex (__mingw_vfprintf of dav1d) nor
        // kernel32 (GetThreadGroupAffinity) are linked. The system import
        // libraries come AFTER the static archives that refer to them (ld does
        // not read an archive twice).
        println!("{link_arg}=-static-libgcc");
        // `-l:libX.a` forces the static archive: with `-lX`, GNU ld prefers
        // `libX.dll.a` (import) even under -Bstatic for PE targets, hence an
        // import of libwinpthread-1.dll.
        //
        // The group is read until everything resolves: with the "win32" MinGW
        // of Ubuntu (GCC 13), libstdc++ calls __gthr_win32_* (libgcc.a) and
        // __emutls_get_address (libgcc_eh.a), and libmingw32 calls signal()
        // from msvcrt. In a plain list those references stayed undefined.
        println!("{link_arg}=-Wl,--start-group");
        println!("{link_arg}=-l:libstdc++.a");
        println!("{link_arg}=-l:libwinpthread.a");
        println!("{link_arg}=-lmingwex");
        println!("{link_arg}=-lmsvcrt");
        println!("{link_arg}=-lmingw32");
        println!("{link_arg}=-l:libgcc.a");
        // __emutls_get_address (emulated TLS of libstdc++) is in libgcc_eh.a
        // with MinGW, not in libgcc.a.
        println!("{link_arg}=-l:libgcc_eh.a");
        println!("{link_arg}=-lkernel32");
        println!("{link_arg}=-luser32");
        println!("{link_arg}=-Wl,--end-group");
    }
}

/// Libraries provided by the GCC driver itself on Windows.
fn windows_runtime_provided(name: &str) -> bool {
    matches!(
        name,
        "stdc++" | "gcc" | "gcc_s" | "gcc_eh" | "winpthread" | "pthread" | "m" | "c" | "mingwex"
            | "mingw32" | "msvcrt"
    )
}
