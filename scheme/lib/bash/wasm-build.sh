# The WebAssembly build system (wasm-component-package, Phase 23): Cargo
# for wasm32-wasip2, offline against the vendored crates, with the
# WebAssembly toolchain; the package's tests (built as command
# components) run under ruix-wasm. Needs cargo-musl.sh and
# build-common.sh. Environment:
#   RUST        rustc-1.98.1-wasm (its cargo and the wasm32-wasip2 std)
#   LLVM        llvm-wasm-1.98.1 (wasm-ld, run by wasm-component-ld; clang
#               for C code in crates)
#   RUIX_WASM   ruix-wasm, the test runner
#   CARGO_FLAGS, CARGO_TEST_FLAGS  further arguments to cargo

src_prepare() {
    ruix_prepare
    cargo_vendor
    cargo_env
    # After the compiler shims: wasm-ld, and clang for wasm32 C code.
    PATH="${PATH}:${LLVM}/bin"
    export PATH
    export CC_wasm32_wasip2="${LLVM}/bin/clang" AR_wasm32_wasip2="${LLVM}/bin/llvm-ar"
    export CARGO_TARGET_DIR="${PWD}/target"
    export CARGO_TARGET_WASM32_WASIP2_RUNNER="${RUIX_WASM}/bin/ruix-wasm run"
    export CARGO_PROFILE_RELEASE_STRIP=debuginfo
}

src_configure() {
    :
}

src_compile() {
    cargo build --release --locked --offline --target wasm32-wasip2 ${CARGO_FLAGS}
    if ruix_run_tests; then
        cargo test --release --locked --offline --target wasm32-wasip2 \
            ${CARGO_FLAGS} ${CARGO_TEST_FLAGS}
    fi
}

src_install() {
    mkdir -p "${PREFIX}/lib/wasm"
    find target/wasm32-wasip2/release -maxdepth 1 -name '*.wasm' -exec cp {} "${PREFIX}/lib/wasm/" \;
    test -n "$(ls "${PREFIX}/lib/wasm")"
    ruix_finish_install
}
