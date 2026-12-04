# rustc 1.90.0 and cargo, compiled by mrustc 0.12.0 for ruix (Phase 7 R4).
#
# Follows mrustc's build-1.90.0.sh: patch the rustc source with mrustc's
# rustc-1.90.0-src.patch, build the standard library (LIBS), then rustc
# (with LLVM) and cargo with minicargo. Differences:
#   - the rustc source is the pinned .tar.xz, unpacked here and marked
#     extracted (with a placeholder .tar.gz), so minicargo.mk downloads
#     nothing;
#   - mrustc and minicargo are the prebuilt ones (MRUSTC), not rebuilt;
#   - target x86_64-unknown-linux-musl, with gcc/g++ wrappers for the GCC
#     with shared target libraries (GCC) that link dynamically against the
#     256-key musl (MUSL), for mrustc's C output and for the C/C++ the
#     build scripts compile (rustc_llvm's wrapper, cargo's vendored
#     OpenSSL, libgit2, curl);
#   - LLVM is the separately built llvm-rust-1.90.0 (LLVM).
# The tests of build-1.90.0.sh are not run. The output's rustc has no
# matching standard library yet: the next step builds one with it.

# x86_64-unknown-linux-musl links statically by default (crt-static), which
# needs musl's self-contained start files and LLVM's libunwind.a. ruix's
# Rust links dynamically against the system musl, with GCC's libgcc_s, as
# StageX's does: flip the default in the rustc source.
musl_default_dynamic() {
    spec="$1/compiler/rustc_target/src/spec/targets/x86_64_unknown_linux_musl.rs"
    sed -i 's/base.crt_static_default = true;/base.crt_static_default = false;/' "${spec}"
    grep -q 'base.crt_static_default = false;' "${spec}"
}

# rustc finds its sysroot with dladdr on its own code, which fails in a
# statically linked program such as this mrustc-built rustc; rustc 1.90
# computes the default sysroot even when --sysroot is given, and panics.
# Fall back to the executable's path instead (run_rustc passes --sysroot).
# The rustc builds after this one are dynamically linked and unpatched.
static_rustc_sysroot() {
    file="$1/compiler/rustc_session/src/filesearch.rs"
    sed -i 's|^                    return Err("dladdr failed".into());$|                    return std::env::current_exe().map_err(\|e\| e.to_string());|' "${file}"
    grep -q 'return std::env::current_exe().map_err(|e| e.to_string());' "${file}"
}

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=mrustc
    cp -R "${MRUSTC}/share/mrustc" mrustc
    chmod -R u+w mrustc
    cd mrustc
    xz -dc "${DISTFILES}/rustc-1.90.0-src.tar.xz" | tar --no-same-owner -xf -
    musl_default_dynamic rustc-1.90.0-src
    static_rustc_sysroot rustc-1.90.0-src
    # minicargo.mk's `extracted` depends on rustc-1.90.0-src.tar.gz, which it
    # would download with curl: an empty, older placeholder satisfies it.
    : > rustc-1.90.0-src.tar.gz
    touch -d @0 rustc-1.90.0-src.tar.gz
    touch rustc-1.90.0-src/extracted
    cd ..
}

src_prepare() {
    shim="${base_dir}/../shim"
    mkdir -p "${shim}"
    # rustc and cargo are linked dynamically, as StageX's are: rustc loads
    # proc-macro crates with dlopen, which a static musl program cannot do.
    # The C library is the 256-key musl (MUSL), also as the program
    # interpreter (not the system /lib one, which has 128 keys); libgcc_s
    # and libstdc++ come from the GCC with shared target libraries (GCC).
    for tool in cc:gcc c++:g++; do
        printf '#!/bin/sh\nexec %s/bin/%s --sysroot=%s -Wl,--dynamic-linker=%s/lib/libc.so -Wl,-rpath,%s/lib -Wl,-rpath,%s/lib64 "$@"\n' \
            "${GCC}" "${tool#*:}" "${MUSL}" "${MUSL}" "${MUSL}" "${GCC}" > "${shim}/musl-${tool%%:*}"
    done
    chmod 755 "${shim}/musl-cc" "${shim}/musl-c++"
    CC="${shim}/musl-cc"
    CXX="${shim}/musl-c++"
    export CC CXX
    export CC_x86_64_unknown_linux_musl="${CC}" CXX_x86_64_unknown_linux_musl="${CXX}"
    export CC_x86_64_linux_musl="${CC}"
    export MRUSTC_PATH="${MRUSTC}/share/mrustc/bin/mrustc"
    export MRUSTC_TARGET_VER=1.90
    # cargo refuses to start without a home directory (even for --version).
    HOME="${base_dir}/../home"
    mkdir -p "${HOME}"
    export HOME
    # rustc_llvm links the static LLVM and libstdc++.
    export LLVM_STATIC_STDCPP="$("${CXX}" -print-file-name=libstdc++.a)"
}

src_configure() {
    :
}

mrustc_make() {
    # A native build: this mrustc's default target is
    # x86_64-unknown-linux-musl, so there is no MRUSTC_TARGET. (With one,
    # minicargo looks for the host libraries of build scripts and proc
    # macros in a second, non-cross output directory.) OUTDIR_SUF from the
    # environment, as in build-1.90.0.sh; LLVM_CONFIG on the command line,
    # to replace minicargo.mk's in-tree LLVM.
    OUTDIR_SUF=-1.90.0 make -f minicargo.mk \
        RUSTC_VERSION=1.90.0 RUSTC_TARGET=x86_64-unknown-linux-musl \
        MRUSTC="${MRUSTC}/share/mrustc/bin/mrustc" MINICARGO="${MRUSTC}/share/mrustc/bin/minicargo" \
        LLVM_CONFIG="${LLVM}/bin/llvm-config" \
        PARLEVEL="${RUIX_BUILD_CORES:-1}" "$@"
}

src_compile() {
    out=output-1.90.0
    mrustc_make RUSTCSRC
    mrustc_make LIBS
    RUSTC_INSTALL_BINDIR=bin mrustc_make "${out}/rustc"
    "./${out}/rustc" --version
    mrustc_make "${out}/cargo"
    "./${out}/cargo" --version
}

src_install() {
    out=output-1.90.0
    mkdir -p "${PREFIX}/bin"
    cp "${out}/rustc" "${out}/cargo" "${PREFIX}/bin/"
}
