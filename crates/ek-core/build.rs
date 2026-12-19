// UnRAR (RAR support, from the `unrar` crate) calls Windows APIs from advapi32
// (registry, process token), crypt32 (CryptProtectMemory for passwords in memory)
// and user32 / ole32 / shell32. Recent Rust no longer links advapi32 for std, so ask
// for these here.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        for lib in ["advapi32", "crypt32", "user32", "ole32", "shell32", "powrprof"] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
}
