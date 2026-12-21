# Appended to rustc-xpy.sh for rustc 1.98.1-gnu (Phase 27 step 5): rustc
# and cargo running on glibc, for Rust programs linked against glibc
# (cargo-package's `(link-against-glibc)`). Their build scripts and
# procedural macros are glibc programs too, so bindgen's build scripts can
# load libclang (niri's PipeWire bindings, xwayland-satellite's
# xcb-cursor ones). x.py builds on musl (the build compiler, stage 1,
# against LLVM, R4's LLVM 22) and compiles the glibc compiler and its
# standard library (stage 2) against LLVM_GNU, llvm-23.1.8's shared
# libLLVM, with the glibc GCC.
#
#   LLVM_GNU     llvm-23.1.8 (llvm-config, libLLVM.so)
#   GNU_GCC      the glibc GCC (x86_64-unknown-linux-gnu-gcc)
#   GLIBC        glibc
#   OPENSSL_GNU  OpenSSL against glibc, for cargo (linked dynamically)

host=x86_64-unknown-linux-gnu

eval "$(declare -f src_prepare | sed '1s/src_prepare/xpy_prepare/')"
src_prepare() {
    xpy_prepare
    # LLVM 23 removed the x86 feature amx-tf32, which rustc 1.98.1 still
    # passes on: none, with LLVM 23 or later (as rustc does for features
    # other LLVM versions removed).
    util=compiler/rustc_codegen_llvm/src/llvm_util.rs
    test "$(grep -c '"pclmulqdq" => Some(LLVMFeature::new("pclmul")),' "${util}")" = 1
    sed -i 's/^\( *\)"pclmulqdq" => Some(LLVMFeature::new("pclmul")),/\1"amx-tf32" if major >= 23 => None,\n&/' "${util}"
    grep -q '"amx-tf32" if major >= 23 => None,' "${util}"
    # The glibc compiler, with the run-time paths every glibc program of
    # the build needs (build scripts run in the build): glibc, GCC's
    # libraries (libgcc_s, libstdc++), libLLVM and OpenSSL (cargo's).
    for tool in gcc:gcc cc:gcc g++:g++ c++:g++; do
        printf '#!/bin/sh\nexec %s/bin/x86_64-unknown-linux-gnu-%s -Wl,--enable-new-dtags -Wl,-rpath,%s/lib -Wl,-rpath,%s/x86_64-unknown-linux-gnu/lib64 -Wl,-rpath,%s/lib -Wl,-rpath,%s/lib "$@"\n' \
            "${GNU_GCC}" "${tool#*:}" "${GLIBC}" "${GNU_GCC}" "${LLVM_GNU}" "${OPENSSL_GNU}" > "${shim}/gnu-${tool%%:*}"
        chmod 755 "${shim}/gnu-${tool%%:*}"
    done
    # cargo for glibc links the glibc OpenSSL, dynamically.
    export X86_64_UNKNOWN_LINUX_GNU_OPENSSL_DIR="${OPENSSL_GNU}"
    export X86_64_UNKNOWN_LINUX_GNU_OPENSSL_STATIC=0
}

eval "$(declare -f src_configure | sed '1s/src_configure/xpy_configure/')"
src_configure() {
    xpy_configure
    sed -i "s|^host = \[\"${triple}\"\]$|host = [\"${host}\"]|; s|^target = \[\"${triple}\"\]$|target = [\"${host}\"]|" bootstrap.toml
    grep -q "^host = \[\"${host}\"\]$" bootstrap.toml
    grep -q "^target = \[\"${host}\"\]$" bootstrap.toml
    cat >> bootstrap.toml <<TOML

[target.${host}]
llvm-config = "${LLVM_GNU}/bin/llvm-config"
cc = "${base_dir}/../shim/gnu-cc"
cxx = "${base_dir}/../shim/gnu-c++"
linker = "${base_dir}/../shim/gnu-cc"
ar = "ar"
TOML
}

src_compile() {
    # The compiler for the glibc host by name: `build library` alone makes
    # only the glibc standard library (and a second musl compiler).
    python3 x.py build --stage 2 --host "${host}" --target "${host}" compiler library
    python3 x.py build --stage 2 --host "${host}" --target "${host}" src/tools/cargo
}

src_install() {
    stage2="build/${host}/stage2"
    mkdir -p "${PREFIX}"
    cp -R "${stage2}/bin" "${stage2}/lib" "${PREFIX}/"
    cargo=$(find build -path "*/${host}/release/cargo" -type f | head -n 1)
    test -n "${cargo}"
    cp "${cargo}" "${PREFIX}/bin/cargo"
    # The glibc standard library: in stage 2's sysroot, or else in the
    # stage-1 sysroot it was built in (the same compiler version, which
    # bootstrap's uplift relies on).
    rustlib="${PREFIX}/lib/rustlib/${host}/lib"
    mkdir -p "${rustlib}"
    if ! ls "${rustlib}"/libstd-*.rlib > /dev/null 2>&1; then
        echo "rustc-1.98.1-gnu: no std in stage 2's sysroot; the glibc std rlibs:"
        find build -name 'libstd-*.rlib' -path "*/${host}/*"
        std=$(find build -name 'libstd-*.rlib' -path "*/rustlib/${host}/lib/*" | head -n 1)
        test -n "${std}"
        cp -R "$(dirname "${std}")/." "${rustlib}/"
    fi
    ls "${rustlib}"/libstd-*.rlib
    "${PREFIX}/bin/rustc" --version --verbose | grep -qx "host: ${host}"
    "${PREFIX}/bin/cargo" --version
    # A glibc program, linked by the glibc GCC (each step's output and
    # status shown: a failure here once printed nothing).
    printf 'fn main() { println!("hello from rustc 1.98.1 on glibc"); }\n' > hello.rs
    status=0
    RUST_BACKTRACE=1 "${PREFIX}/bin/rustc" -O -C linker="${base_dir}/../shim/gnu-cc" hello.rs -o hello \
        > rustc.log 2>&1 || status=$?
    cat rustc.log
    echo "rustc-1.98.1-gnu: rustc hello.rs: exit status ${status}"
    test "${status}" = 0
    status=0
    ./hello > hello.log 2>&1 || status=$?
    cat hello.log
    echo "rustc-1.98.1-gnu: ./hello: exit status ${status}"
    test "${status}" = 0
}
