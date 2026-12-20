# Appended to cargo-musl.sh by cargo-package's (link-against-glibc) (Phase
# 27): the program is built for x86_64-unknown-linux-gnu, linked
# dynamically against glibc by the glibc GCC, with the standard library of
# rust-std-1.98.1-gnu (rust-glibc.scm) as the sysroot of its own crates;
# build scripts and proc macros stay musl (rustc's sysroot). C code in
# crates is compiled for glibc too, and pkg-config answers for the build
# inputs (PKG_CONFIG_PATH, set by build-system.scm). RUNPATH, as for C
# packages, lists where the program may load libraries from; installation
# trims it (shrink-runpath).
#
#   RUST_STD_GNU  the rust-std-1.98.1-gnu sysroot

cargo_triple=x86_64-unknown-linux-gnu

eval "$(declare -f cargo_env | sed '1s/^cargo_env/cargo_env_musl/')"
cargo_env() {
    cargo_env_musl
    rpath=" -C link-arg=-Wl,--enable-new-dtags"
    for dir in $(printf '%s' "${RUNPATH}" | tr ':' ' '); do
        rpath="${rpath} -C link-arg=-Wl,-rpath,${dir}"
    done
    # The glibc GCC is a cross compiler, which ignores LIBRARY_PATH: the
    # inputs' libraries (crates linking without pkg-config) by -L, and the
    # libraries those libraries need by -rpath-link (a cross linker finds
    # them no other way).
    for dir in $(printf '%s' "${LIBRARY_PATH}" | tr ':' ' '); do
        rpath="${rpath} -L native=${dir} -C link-arg=-Wl,-rpath-link,${dir}"
    done
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-unknown-linux-gnu-gcc
    # CARGO_GLIBC_RUSTFLAGS: the recipe's own (build-environment).
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="--sysroot=${RUST_STD_GNU}${rpath} ${CARGO_GLIBC_RUSTFLAGS:-}"
    export CC_x86_64_unknown_linux_gnu=x86_64-unknown-linux-gnu-gcc
    export CXX_x86_64_unknown_linux_gnu=x86_64-unknown-linux-gnu-g++
    export AR_x86_64_unknown_linux_gnu=ar
    # The host (musl) is not the target (glibc): pkg-config's crate asks
    # for leave to answer.
    export PKG_CONFIG_ALLOW_CROSS=1
}
