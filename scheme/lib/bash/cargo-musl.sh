# Shared by the Cargo builds on the source-built Rust (Phase 7 R5),
# prepended to each step's script.
#
#   RUST    the rustc 1.98.1 prefix (bin/rustc, bin/cargo)
#   GCC     the GCC with shared target libraries (C code in crates; build
#           scripts link against libgcc_s)
#   MUSL    the system musl
#
# cargo_vendor unpacks the step's pinned crate archives (DISTFILES/
# <name>-<version>.crate, whose SHA-256 is Cargo.lock's checksum) into a
# cargo directory source; cargo_env points cargo at it, offline, with
# compiler shims, and makes target binaries static (not static-pie: the
# system musl's libc.a is not position-independent); build scripts and
# proc macros stay dynamic, as rustc loads proc macros.

cargo_triple=x86_64-unknown-linux-musl

cargo_vendor() {
    vendor="${base_dir}/../vendor"
    mkdir -p "${vendor}"
    for crate in "${DISTFILES}"/*.crate; do
        name=$(basename "${crate}" .crate)
        gzip -dc "${crate}" | tar --no-same-owner -C "${vendor}" -xf -
        test -f "${vendor}/${name}/Cargo.toml"
        # cargo checks the archive checksum against Cargo.lock; the files
        # map may be empty.
        sum=$(sha256sum "${crate}" | cut -d' ' -f1)
        printf '{"files":{},"package":"%s"}' "${sum}" > "${vendor}/${name}/.cargo-checksum.json"
    done
}

cargo_env() {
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
    cat > "${CARGO_HOME}/config.toml" <<CONFIG
[source.crates-io]
replace-with = "vendored"

[source.vendored]
directory = "${base_dir}/../vendor"

[net]
offline = true
CONFIG
    export PATH HOME CARGO_HOME
    export CC="${shim}/cc" CXX="${shim}/c++" AR=ar
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER="${shim}/cc"
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-feature=+crt-static -C relocation-model=static"
    export CARGO_BUILD_JOBS="${RUIX_BUILD_CORES:-1}"
    export CARGO_INCREMENTAL=0 SOURCE_DATE_EPOCH=0
    # Thin-local LTO's .llvm.<hash> symbol suffixes are not reproducible
    # (rust-lang/rust#126976); see rustc-xpy.sh.
    export CARGO_PROFILE_RELEASE_LTO=off
}
