fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if pkg_config::Config::new().probe("libcrypto").is_err() {
        println!("cargo:rustc-link-lib=crypto");
    }
    if pkg_config::Config::new().probe("libssl").is_err() {
        println!("cargo:rustc-link-lib=ssl");
    }
}
