// The build platform derivations must name: the CPU and kernel builds run
// on. Sandboxed builds never use the orchestrator's own C library, so a
// musl-linked ruix (the source-built one of Phase 7 R5) builds the same
// plans as a glibc-linked one; Linux platforms keep the `-gnu` name the
// frozen IR's derivations use (`x86_64-unknown-linux-gnu`).
fn main() {
    let target = std::env::var("TARGET").unwrap();
    let platform = match target.strip_suffix("-linux-musl") {
        Some(base) => format!("{base}-linux-gnu"),
        None => target,
    };
    println!("cargo:rustc-env=RUIX_BUILD_PLATFORM={platform}");
}
