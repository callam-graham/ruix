# Appended to cargo-musl.sh by cargo-package's (link-against-glibc) (Phase
# 27): the program is built for x86_64-unknown-linux-gnu by rustc and
# cargo running on glibc (RUST is rustc-1.98.1-gnu, rust-glibc.scm),
# linked dynamically against glibc by the glibc GCC. Build scripts and
# proc macros are glibc programs too (bindgen's build scripts load
# libclang: LIBCLANG_PATH, set by build-system.scm with LLVM among the
# inputs). C code in crates is compiled for glibc, and pkg-config answers
# for the build inputs (PKG_CONFIG_PATH, set by build-system.scm).
# RUNPATH, as for C packages, lists where the program may load libraries
# from; installation trims it (shrink-runpath).
#
#   GNU_GCC  the glibc GCC
#   GLIBC    glibc

cargo_triple=x86_64-unknown-linux-gnu

eval "$(declare -f cargo_env | sed '1s/^cargo_env/cargo_env_musl/')"
cargo_env() {
    cargo_env_musl
    # The glibc compiler, with the run-time paths build scripts need to run
    # in the build (glibc, libgcc_s); shrink-runpath trims installed
    # programs' RUNPATHs to what they load.
    for tool in cc:gcc c++:g++; do
        printf '#!/bin/sh\nexec %s/bin/x86_64-unknown-linux-gnu-%s -Wl,--enable-new-dtags -Wl,-rpath,%s/lib -Wl,-rpath,%s/x86_64-unknown-linux-gnu/lib64 "$@"\n' \
            "${GNU_GCC}" "${tool#*:}" "${GLIBC}" "${GNU_GCC}" > "${shim}/gnu-${tool%%:*}"
        chmod 755 "${shim}/gnu-${tool%%:*}"
    done
    rpath=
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
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="${shim}/gnu-cc"
    # CARGO_GLIBC_RUSTFLAGS: the recipe's own (build-environment).
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="${rpath# } ${CARGO_GLIBC_RUSTFLAGS:-}"
    export CC="${shim}/gnu-cc" CXX="${shim}/gnu-c++"
    export CC_x86_64_unknown_linux_gnu="${shim}/gnu-cc"
    export CXX_x86_64_unknown_linux_gnu="${shim}/gnu-c++"
    export AR_x86_64_unknown_linux_gnu=ar
}
