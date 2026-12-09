# LLVM 22 from rustc 1.98.1's src/llvm-project, for the Rust chain, built by
# the native GCC 13.4.0 with CMake 3.31.10 and Python 3.13.18 for ruix
# (Phase 7 R4). This is the LLVM rustc 1.98.1 ships with; the x.py builds
# of rustc 1.96.1 to 1.98.1 link it (static libraries, llvm-config), as
# they need LLVM 21 or later. Same configuration as llvm-rust-1.90.0.sh.
# Options follow mrustc's minicargo.mk (X86 only here, no
# zlib/terminfo/libedit, no tests, examples, docs or benchmarks), linked
# statically against the system musl (MUSL). Only src/llvm-project is
# unpacked from the rustc source archive. The shared libraries (libLTO,
# libRemarks, libLLVM, plugins) are not built: GCC 13.4.0 here has only a
# non-PIC static libstdc++, and rustc links the static LLVM libraries.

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
        -DLLVM_TARGETS_TO_BUILD=X86 \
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
}
