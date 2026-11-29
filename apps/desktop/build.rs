// Only the release workflow stamps a channel. Local, lab and debug binaries never start a checker.
fn main() {
    for var in ["CRYPT_RELEASE_CHANNEL", "CRYPT_RELEASE_VERSION", "CRYPT_BUILD_NUMBER", "CRYPT_UPDATE_PUBLIC_KEY"] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    if std::env::var_os("CARGO_FEATURE_LAB").is_some() || std::env::var("PROFILE").as_deref() != Ok("release") {
        return;
    }
    let Ok(channel) = std::env::var("CRYPT_RELEASE_CHANNEL") else {
        return;
    };
    assert!(matches!(channel.as_str(), "stable" | "dev"), "unknown release channel");
    assert!(
        std::env::var("CRYPT_RELEASE_VERSION").is_ok_and(|v| !v.is_empty()),
        "missing release version"
    );
    assert!(
        std::env::var("CRYPT_UPDATE_PUBLIC_KEY").is_ok_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())),
        "missing Ed25519 public key"
    );
    println!("cargo:rustc-cfg=crypt_release");
}
