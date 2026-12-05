# rustc 1.90.0 rebuilt by the mrustc-built rustc, with its standard
# library, for ruix (Phase 7 R4): mrustc's run_rustc, as StageX uses it.
#
# The mrustc-built rustc (RUSTC_M; machine code from mrustc's C, slow, and
# with no standard library of its own) first builds the standard library
# with minicargo, then again with cargo (with shared libraries); cargo then
# builds an optimised rustc against that, and that rustc builds the final
# standard library. Only run_rustc's rustc and libstd targets are built:
# the mrustc-built cargo serves as cargo.
#
# Everything links dynamically against the system musl (MUSL), through
# gcc/g++ wrappers for the GCC with shared target libraries (GCC), which
# add a RUNPATH to its lib64 (libgcc_s, libstdc++). LLVM is
# llvm-rust-1.90.0 (LLVM). The output is a Rust prefix: bin/rustc (the
# real binary; run_rustc's bin/rustc is a wrapper naming build
# directories), bin/cargo (the mrustc-built one), lib/ (librustc_driver,
# libstd), lib/rustlib/x86_64-unknown-linux-musl/lib (the standard
# library).

musl_default_dynamic() {
    spec="$1/compiler/rustc_target/src/spec/targets/x86_64_unknown_linux_musl.rs"
    sed -i 's/base.crt_static_default = true;/base.crt_static_default = false;/' "${spec}"
    grep -q 'base.crt_static_default = false;' "${spec}"
}

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=mrustc
    cp -R "${MRUSTC}/share/mrustc" mrustc
    chmod -R u+w mrustc
    cd mrustc
    xz -dc "${DISTFILES}/rustc-1.90.0-src.tar.xz" | tar --no-same-owner -xf -
    musl_default_dynamic rustc-1.90.0-src
    : > rustc-1.90.0-src.tar.gz
    touch -d @0 rustc-1.90.0-src.tar.gz
    touch rustc-1.90.0-src/extracted
    cd ..
}

src_prepare() {
    shim="${base_dir}/../shim"
    mkdir -p "${shim}"
    for tool in gcc:gcc cc:gcc g++:g++ c++:g++; do
        printf '#!/bin/sh\nexec %s/bin/%s --sysroot=%s -Wl,-rpath,%s/lib64 "$@"\n' \
            "${GCC}" "${tool#*:}" "${MUSL}" "${GCC}" > "${shim}/${tool%%:*}"
        chmod 755 "${shim}/${tool%%:*}"
    done
    PATH="${shim}:${PATH}"
    CC="${shim}/cc"
    CXX="${shim}/c++"
    export PATH CC CXX
    export CC_x86_64_unknown_linux_musl="${CC}" CXX_x86_64_unknown_linux_musl="${CXX}"
    export MRUSTC_TARGET_VER=1.90
    # cargo refuses to start without a home directory.
    HOME="${base_dir}/../home"
    mkdir -p "${HOME}"
    export HOME
    # run_rustc's stage 0: the mrustc-built rustc and cargo, where its
    # makefile expects mrustc's own build (so it builds neither again).
    mkdir -p output-1.90.0
    cp "${RUSTC_M}/bin/rustc" "${RUSTC_M}/bin/cargo" output-1.90.0/
}

src_configure() {
    :
}

run_rustc_make() {
    OUTDIR_SUF=-1.90.0 make -C run_rustc \
        RUSTC_VERSION=1.90.0 RUSTC_CHANNEL=stable RUSTC_TARGET=x86_64-unknown-linux-musl \
        MINICARGO="${MRUSTC}/share/mrustc/bin/minicargo" \
        LLVM_CONFIG="${LLVM}/bin/llvm-config" \
        PARLEVEL="${RUIX_BUILD_CORES:-1}" V= "$@"
}

src_compile() {
    # Apply mrustc's rustc patch, as the rustc build did.
    OUTDIR_SUF=-1.90.0 make -f minicargo.mk RUSTC_VERSION=1.90.0 RUSTCSRC
    # rustc finds its sysroot with dladdr, which fails in the statically
    # linked mrustc-built rustc ("Failed finding sysroot"); its argv[0]
    # fallback tests lib/rustlib relative to the working directory. So each
    # run_rustc stage's bin/rustc is a wrapper passing --sysroot: the stage
    # directory, which dladdr would give a dynamically linked rustc. They
    # are created before make, newer than ../output-1.90.0/rustc, so its
    # copy rules leave them alone.
    rustc_m="$(pwd)/output-1.90.0/rustc"
    for stage in prefix-s prefix-2; do
        bin="run_rustc/output-1.90.0/${stage}/bin"
        mkdir -p "${bin}"
        printf '#!/bin/sh\nexec %s --sysroot "$(dirname "$0")/.." "$@"\n' "${rustc_m}" > "${bin}/rustc"
        chmod 755 "${bin}/rustc"
    done
    cp output-1.90.0/cargo run_rustc/output-1.90.0/prefix-s/bin/cargo
    run_rustc/output-1.90.0/prefix-s/bin/rustc --version
    out=output-1.90.0/prefix
    run_rustc_make "${out}/bin/rustc"
    run_rustc_make "${out}/lib/rustlib/x86_64-unknown-linux-musl/lib/libstd.rlib"
}

src_install() {
    out=run_rustc/output-1.90.0/prefix
    mkdir -p "${PREFIX}/bin" "${PREFIX}/lib"
    cp "${out}/bin/rustc_binary" "${PREFIX}/bin/rustc"
    cp output-1.90.0/cargo "${PREFIX}/bin/cargo"
    # lib/: the shared libraries the new rustc was linked against
    # (run_rustc's lib/, the stage-2 libstd), then the compiler's own
    # (librustc_driver), without replacing those.
    cp "${out}"/lib/*.so "${PREFIX}/lib/"
    # (cp -n fails when it skips a file in coreutils 9.4; libstd.so is in
    # both, and rustc needs the one it was linked against, the first.)
    for lib in "${out}"/lib/rustlib/x86_64-unknown-linux-musl/lib/*.so; do
        test -e "${PREFIX}/lib/${lib##*/}" || cp "${lib}" "${PREFIX}/lib/"
    done
    ls "${PREFIX}/lib"
    mkdir -p "${PREFIX}/lib/rustlib/x86_64-unknown-linux-musl"
    cp -R "${out}/lib/rustlib/x86_64-unknown-linux-musl/lib" \
        "${PREFIX}/lib/rustlib/x86_64-unknown-linux-musl/"
    # The installed compiler runs from its own prefix and links a program.
    "${PREFIX}/bin/rustc" --version --verbose
    printf 'fn main() { println!("hello from rustc {}", 1 + 89); }\n' > hello.rs
    "${PREFIX}/bin/rustc" -O hello.rs -o hello
    ./hello
}
