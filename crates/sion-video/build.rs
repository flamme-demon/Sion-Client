fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // Optional bundled dependencies live beside this module, not the host.
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
    }
}
