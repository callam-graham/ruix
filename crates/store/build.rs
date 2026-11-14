fn main() {
    println!(
        "cargo:rustc-env=RUIX_BUILD_PLATFORM={}",
        std::env::var("TARGET").unwrap()
    );
}
