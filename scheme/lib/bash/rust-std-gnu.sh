# The Rust standard library for x86_64-unknown-linux-gnu (Phase 27),
# built by the source-built rustc 1.98.1 from the library sources of its
# own source archive, as Xargo built sysroots: cargo builds the `sysroot`
# crate of the library workspace with the `dist` profile x.py uses for
# released standard libraries (bitcode embedded, so programs may use
# LTO), and the rlibs are installed as a sysroot
# (lib/rustlib/x86_64-unknown-linux-gnu/lib). Programs link against glibc
# by passing `--sysroot` for their target crates only (cargo-package's
# `(link-against-glibc)`); build scripts and proc macros stay musl, from
# rustc's own sysroot. Building rlibs links nothing for the target, so no
# glibc is needed here.
#
#   RUST  the rustc 1.98.1 prefix (bin/rustc, bin/cargo)
#   GCC   the GCC with shared target libraries (build scripts)
#   MUSL  the system musl
#
# Offline: the library's vendored crates (library/vendor), locked.

target=x86_64-unknown-linux-gnu

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="rustc-1.98.1-src/library"
    xz -dc "${DISTFILES}/rustc-1.98.1-src.tar.xz" | tar --no-same-owner -xf - rustc-1.98.1-src/library
}

src_prepare() {
    shim="${base_dir}/../shim"
    mkdir -p "${shim}"
    for tool in gcc:gcc cc:gcc g++:g++ c++:g++; do
        printf '#!/bin/sh\nexec %s/bin/%s --sysroot=%s -Wl,-rpath,%s/lib64 "$@"\n' \
            "${GCC}" "${tool#*:}" "${MUSL}" "${GCC}" > "${shim}/${tool%%:*}"
        chmod 755 "${shim}/${tool%%:*}"
    done
    PATH="${shim}:${RUST}/bin:${PATH}"
    HOME="${base_dir}/../home"
    CARGO_HOME="${HOME}/.cargo"
    mkdir -p "${CARGO_HOME}"
    # library/.cargo/config.toml points crates.io at library/vendor.
    grep -q 'vendored-sources' .cargo/config.toml
    cat > "${CARGO_HOME}/config.toml" <<CONFIG
[net]
offline = true
CONFIG
    export PATH HOME CARGO_HOME
    export CC="${shim}/cc" CXX="${shim}/c++" AR=ar
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER="${shim}/cc"
    export CARGO_BUILD_JOBS="${RUIX_BUILD_CORES:-1}"
    export CARGO_INCREMENTAL=0 SOURCE_DATE_EPOCH=0
    # The standard library's own crates use unstable features, and the
    # workspace profile-rustflags, as x.py's builds do.
    export RUSTC_BOOTSTRAP=1
    # As x.py: the crates of the sysroot are unstable to programs unless
    # marked (so a program's own hashbrown, say, is not mistaken for std's),
    # MIR is kept for inlining, and the library hash is fixed.
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-Zforce-unstable-if-unmarked -Zinline-mir -Zinline-mir-preserve-debug"
    export __CARGO_DEFAULT_LIB_METADATA=ruix-std-1.98.1
    # No debug information: it would name this build's directories.
    export CARGO_PROFILE_DIST_DEBUG=0
}

src_configure() {
    :
}

src_compile() {
    cargo build --profile dist --locked --offline --target "${target}" \
        --manifest-path sysroot/Cargo.toml --features "panic-unwind backtrace"
}

src_install() {
    lib="${PREFIX}/lib/rustlib/${target}/lib"
    mkdir -p "${lib}"
    deps="target/${target}/dist/deps"
    cp "${deps}"/*.rlib "${lib}/"
    rm -f "${lib}"/libsysroot-*.rlib
    for crate in std core alloc proc_macro test panic_abort panic_unwind; do
        ls "${lib}/lib${crate}-"*.rlib > /dev/null
    done
}
