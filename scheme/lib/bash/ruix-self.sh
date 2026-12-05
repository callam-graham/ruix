# ruix itself (the `ruix` command and the `ruix-init` PID 1), built from a
# pinned commit by the source-built rustc and cargo 1.98.1, for ruix
# (Phase 7 R5). Statically linked against the system musl, so they run on
# any x86_64 Linux host, outside the store too.
#
#   COMMIT  the ruix commit; its GitHub archive is ruix-${COMMIT}.tar.gz
#   RUST    the rustc 1.98.1 prefix (bin/rustc, bin/cargo)
#   GCC     the GCC with shared target libraries (C code in crates: SQLite,
#           zstd, xz, ring; build scripts link against libgcc_s)
#   MUSL    the system musl
#
# Crates come from the archives in DISTFILES (<name>-<version>.crate,
# pinned to Cargo.lock's checksums by ruix-crates.scm), unpacked into a
# cargo directory source; cargo runs offline with the lock file as is.

triple=x86_64-unknown-linux-musl

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="ruix-${COMMIT}"
    gzip -dc "${DISTFILES}/ruix-${COMMIT}.tar.gz" | tar --no-same-owner -xf -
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
    # Static binaries for the target; build scripts and proc macros (the
    # host) stay dynamic, as rustc needs to load proc macros. Not
    # static-pie: the system musl's libc.a is not position-independent.
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-feature=+crt-static -C relocation-model=static"
    export CARGO_BUILD_JOBS="${RUIX_BUILD_CORES:-1}"
    export CARGO_INCREMENTAL=0 SOURCE_DATE_EPOCH=0
}

src_configure() {
    :
}

src_compile() {
    cargo build --release --locked --offline --target "${triple}" --bin ruix --bin ruix-init
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp "target/${triple}/release/ruix" "target/${triple}/release/ruix-init" "${PREFIX}/bin/"
    # The built ruix evaluates and checks its own recipes.
    "${PREFIX}/bin/ruix" check-recipes
}
