fn main() {
    // Chained fixups avoid a misaligned LINKEDIT string table rejected by
    // Apple's arm64 linker and loader with the macOS 27 SDK.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64")
    {
        println!("cargo::rustc-link-arg-cdylib=-Wl,-fixup_chains");
    }
}
