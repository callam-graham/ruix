# The Cargo build system (cargo-package): cargo build, cargo test, cargo
# install, offline against the vendored crates, statically linked against
# musl. Needs cargo-musl.sh and build-common.sh. Environment:
#   CARGO_FLAGS          further arguments to cargo build, test and install
#   CARGO_TEST_FLAGS     further arguments to cargo test
#   CARGO_INSTALL_PATHS  the packages to install (directories; ".")
#   CARGO_PACKAGES       workspace members to build and test (-p each), or
#                        empty for the default members

src_prepare() {
    ruix_prepare
    cargo_vendor
    cargo_env
    # C code in crates (jemalloc's, say) may call libgcc's helpers
    # (__popcountdi2), which Rust's self-contained musl link leaves out.
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="${CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS} -C link-arg=-lgcc"
    export CARGO_TARGET_DIR="${PWD}/target"
    # No debug information in installed programs (as Guix's strip phase):
    # it names the C library's headers, which would enter the closure.
    export CARGO_PROFILE_RELEASE_STRIP=debuginfo
}

src_configure() {
    :
}

src_compile() {
    members=
    for member in ${CARGO_PACKAGES}; do
        members="${members} -p ${member}"
    done
    cargo build --release --locked --offline --target "${cargo_triple}" ${members} ${CARGO_FLAGS}
    if ruix_run_tests; then
        cargo test --release --locked --offline --target "${cargo_triple}" \
            ${members} ${CARGO_FLAGS} ${CARGO_TEST_FLAGS}
    fi
}

src_install() {
    for path in ${CARGO_INSTALL_PATHS}; do
        cargo install --path "${path}" --root "${PREFIX}" --locked --offline --no-track \
            --target "${cargo_triple}" ${CARGO_FLAGS}
    done
    ruix_finish_install
}
