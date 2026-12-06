# rustc ${VERSION} and cargo, built with x.py by the previous rustc (PREV),
# for ruix (Phase 7 R4); one step of the ladder from the rustc 1.90.0 that
# mrustc's run_rustc built to the pinned 1.98.1. Follows StageX's
# intermediate builds: `x.py build --stage 1 library` and
# `src/tools/cargo`, whose stage-1 sysroot and cargo are the output (a Rust
# prefix: bin/rustc, bin/cargo, lib/, lib/rustlib/<triple>/lib).
#
#   VERSION   the rustc version (its rustc-<VERSION>-src.tar.xz is pinned)
#   PREV      the previous rustc prefix (stage 0: its rustc and cargo)
#   LLVM      the LLVM to link (llvm-config), at least the version's minimum
#   GCC       the GCC with shared target libraries (libgcc_s, libstdc++)
#   MUSL      the system musl, linked dynamically (crt-static off)
#   OPENSSL   static OpenSSL for cargo (as StageX, OPENSSL_NO_VENDOR)
#
# Offline: dependencies are the tarball's vendored crates, locked.

triple=x86_64-unknown-linux-musl

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="rustc-${VERSION}-src"
    xz -dc "${DISTFILES}/rustc-${VERSION}-src.tar.xz" | tar --no-same-owner -xf -
}

src_prepare() {
    # musl links dynamically by default, as in the mrustc-built rustc.
    spec="compiler/rustc_target/src/spec/targets/x86_64_unknown_linux_musl.rs"
    sed -i 's/base.crt_static_default = true;/base.crt_static_default = false;/' "${spec}"
    grep -q 'base.crt_static_default = false;' "${spec}"

    shim="${base_dir}/../shim"
    mkdir -p "${shim}"
    for tool in gcc:gcc cc:gcc g++:g++ c++:g++; do
        printf '#!/bin/sh\nexec %s/bin/%s --sysroot=%s -Wl,-rpath,%s/lib64 "$@"\n' \
            "${GCC}" "${tool#*:}" "${MUSL}" "${GCC}" > "${shim}/${tool%%:*}"
        chmod 755 "${shim}/${tool%%:*}"
    done
    PATH="${shim}:${PATH}"
    export PATH
    HOME="${base_dir}/../home"
    CARGO_HOME="${HOME}/.cargo"
    mkdir -p "${CARGO_HOME}"
    export HOME CARGO_HOME
    export OPENSSL_NO_VENDOR=1 OPENSSL_STATIC=1 OPENSSL_DIR="${OPENSSL}"
    # No LTO (rust.lto below covers std and the compiler; bootstrap passes
    # it to cargo only from a stage-1 build compiler): thin-local LTO's
    # promoted-symbol suffixes (.llvm.<module hash>) vary between builds
    # (rust-lang/rust#126976), so librustc_driver's symbol table did.
    export CARGO_PROFILE_RELEASE_LTO=off
}

src_configure() {
    cat > bootstrap.toml <<EOF
change-id = "ignore"

[llvm]
download-ci-llvm = false

[build]
build = "${triple}"
host = ["${triple}"]
target = ["${triple}"]
rustc = "${PREV}/bin/rustc"
cargo = "${PREV}/bin/cargo"
python = "python3"
docs = false
submodules = false
vendor = true
locked-deps = true
extended = false
tools = ["cargo"]
optimized-compiler-builtins = false
jobs = ${RUIX_BUILD_CORES:-1}

[rust]
channel = "stable"
download-rustc = false
lld = false
llvm-tools = false
deny-warnings = false
# No tests are run; the external LLVM has no FileCheck.
codegen-tests = false
rpath = true
debuginfo-level = 0
lto = "off"

[target.${triple}]
llvm-config = "${LLVM}/bin/llvm-config"
crt-static = false
musl-root = "${MUSL}"
cc = "${base_dir}/../shim/cc"
cxx = "${base_dir}/../shim/c++"
linker = "${base_dir}/../shim/cc"
ar = "ar"
EOF
}

src_compile() {
    python3 x.py build --stage 1 library
    python3 x.py build --stage 1 src/tools/cargo
}

src_install() {
    stage1="build/${triple}/stage1"
    mkdir -p "${PREFIX}"
    cp -R "${stage1}/bin" "${stage1}/lib" "${PREFIX}/"
    cargo=$(find "build/${triple}" -path '*/release/cargo' -type f | head -n 1)
    test -n "${cargo}"
    cp "${cargo}" "${PREFIX}/bin/cargo"
    "${PREFIX}/bin/rustc" --version --verbose
    "${PREFIX}/bin/cargo" --version
    printf 'fn main() { println!("hello from rustc {}", "%s"); }\n' "${VERSION}" > hello.rs
    "${PREFIX}/bin/rustc" -O hello.rs -o hello
    ./hello
}
