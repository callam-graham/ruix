# wasi-libc at its wasi-sdk-33 tag (the wasi-sdk Rust 1.98.1's own CI uses)
# for wasm32-wasip2, built by clang from llvm-wasm-1.98.1 (LLVM), for
# ruix's WebAssembly toolchain (Phase 23): Rust's wasm32-wasip2 standard
# library links its libc.a and crt objects. Only the static libraries
# (no libc.so, which needs a compiler-rt wasi-libc would download); no
# wasm-component-ld (likewise downloaded, and only for linking tests).
# wasm-tools comes from the inputs (its CMake finds it on PATH): it adds
# the component type information to crt1-command.o.
# CHECK_SYMBOLS compares the symbols the sysroot defines and needs with
# those the repository expects (its check in the build).

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=wasi-libc-wasi-sdk-33
    gzip -dc "${DISTFILES}/wasi-libc-wasi-sdk-33.tar.gz" | tar --no-same-owner -xf -
}

src_prepare() {
    :
}

src_configure() {
    wasm_tools=$(command -v wasm-tools) || { echo "wasm-tools is not on PATH" >&2; exit 1; }
    cmake -S . -B build -G "Unix Makefiles" \
        -DCMAKE_INSTALL_PREFIX="${PREFIX}" \
        -DCMAKE_C_COMPILER="${LLVM}/bin/clang" \
        -DCMAKE_AR="${LLVM}/bin/llvm-ar" \
        -DCMAKE_NM="${LLVM}/bin/llvm-nm" \
        -DCMAKE_RANLIB="${LLVM}/bin/llvm-ranlib" \
        -DCMAKE_TRY_COMPILE_TARGET_TYPE=STATIC_LIBRARY \
        -DTARGET_TRIPLE=wasm32-wasip2 \
        -DBUILD_SHARED=OFF -DBUILD_TESTS=OFF \
        -DUSE_WASM_COMPONENT_LD=OFF \
        -DCHECK_SYMBOLS=ON \
        -DWASM_TOOLS_EXECUTABLE="${wasm_tools}"
}

src_compile() {
    make -j"${RUIX_BUILD_CORES:-1}" -C build
}

src_install() {
    make -C build install
    for f in libc.a crt1-command.o crt1-reactor.o; do
        test -f "${PREFIX}/lib/wasm32-wasip2/${f}"
    done
}
