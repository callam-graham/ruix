# LLVM 22 from rustc 1.98.1's src/llvm-project with the WebAssembly target,
# clang and lld, for ruix's WebAssembly toolchain (Phase 23): rustc
# 1.98.1-wasm links it, clang builds wasi-libc, and lld's wasm-ld links
# components (through wasm-component-ld). Otherwise as llvm-rust-1.98.1.sh
# (R4), whose recorded output is unchanged: built by the native GCC 13.4.0,
# linked statically against the system musl (MUSL), no tests, examples,
# docs or shared libraries.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=rustc-1.98.1-src/src/llvm-project
    xz -dc "${DISTFILES}/rustc-1.98.1-src.tar.xz" | tar --no-same-owner -xf - rustc-1.98.1-src/src/llvm-project
}

src_prepare() {
    :
}

src_configure() {
    mkdir build
    cd build
    # No clang shared libraries (libclang-cpp.so, libclang.so): they would
    # take the static musl libstdc++, which is not position-independent.
    cmake -G "Unix Makefiles" \
        -DCMAKE_INSTALL_PREFIX="${PREFIX}" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_COMPILER=gcc \
        -DCMAKE_CXX_COMPILER=g++ \
        -DCMAKE_C_FLAGS="--sysroot=${MUSL}" \
        -DCMAKE_CXX_FLAGS="--sysroot=${MUSL}" \
        -DCMAKE_EXE_LINKER_FLAGS="-static" \
        -DLLVM_TARGET_ARCH=x86_64 \
        -DLLVM_DEFAULT_TARGET_TRIPLE=x86_64-unknown-linux-musl \
        -DLLVM_TARGETS_TO_BUILD="X86;WebAssembly" \
        -DLLVM_ENABLE_PROJECTS="clang;lld" \
        -DCLANG_ENABLE_STATIC_ANALYZER=OFF -DCLANG_INCLUDE_TESTS=OFF \
        -DCLANG_INCLUDE_DOCS=OFF -DCLANG_BUILD_EXAMPLES=OFF \
        -DCLANG_LINK_CLANG_DYLIB=OFF -DLLD_BUILD_TOOLS=ON \
        -DCLANG_TOOL_CLANG_SHLIB_BUILD=OFF -DCLANG_TOOL_LIBCLANG_BUILD=OFF \
        -DLLVM_ENABLE_ASSERTIONS=OFF \
        -DLLVM_INCLUDE_EXAMPLES=OFF -DLLVM_INCLUDE_TESTS=OFF \
        -DLLVM_INCLUDE_DOCS=OFF -DLLVM_INCLUDE_BENCHMARKS=OFF \
        -DLLVM_ENABLE_ZLIB=OFF -DLLVM_ENABLE_ZSTD=OFF \
        -DLLVM_ENABLE_TERMINFO=OFF -DLLVM_ENABLE_LIBEDIT=OFF \
        -DLLVM_ENABLE_LIBXML2=OFF -DLLVM_ENABLE_BINDINGS=OFF \
        -DLLVM_TOOL_LTO_BUILD=OFF -DLLVM_TOOL_REMARKS_SHLIB_BUILD=OFF \
        -DLLVM_TOOL_LLVM_SHLIB_BUILD=OFF -DLLVM_ENABLE_PLUGINS=OFF \
        -DPython3_EXECUTABLE="$(command -v python3)" \
        ../llvm
    cd ..
}

src_compile() {
    # RUIX_BUILD_CORES: the builder's run-time parallelism (not hashed).
    make -j"${RUIX_BUILD_CORES:-1}" -C build
}

src_install() {
    make -C build install
    "${PREFIX}/bin/llvm-config" --version
    "${PREFIX}/bin/llvm-config" --targets-built | grep -qw WebAssembly
    # The compiler and linker can target WebAssembly.
    printf 'int f(int x) { return x * 2; }\n' > t.c
    "${PREFIX}/bin/clang" --target=wasm32-unknown-unknown -O2 -c t.c -o t.o
    "${PREFIX}/bin/wasm-ld" --no-entry --export=f t.o -o t.wasm
    test -s t.wasm
}
