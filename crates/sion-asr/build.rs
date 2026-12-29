fn main() {
    for name in ["LIB_DIR", "RUNTIME_DIR", "MODULE_DIR", "BIN_DIR"] {
        let variable = format!("DEP_TRANSCRIBE_CPP_{name}");
        println!("cargo:rerun-if-env-changed={variable}");
        if let Some(value) = std::env::var_os(variable) {
            println!(
                "cargo:{}={}",
                name.to_ascii_lowercase(),
                value.to_string_lossy()
            );
        }
    }
}
