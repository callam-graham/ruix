# CMake 3.31.10 for x86_64, static, built by the native GCC 13.4.0 for ruix
# (Phase 7 R3), for LLVM in the Rust build (R4). Built with its own
# bootstrap script (no CMake needed), with the bundled third-party
# libraries and without OpenSSL. It needs the Linux UAPI headers, so it is
# compiled against the system musl (MUSL, which has them) and linked
# -static, like Linux's host programs.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    :
}

src_configure() {
    CC="gcc --sysroot=${MUSL} -static" CXX="g++ --sysroot=${MUSL} -static" \
    /bin/sh ./bootstrap \
        --prefix="${PREFIX}" \
        --parallel=1 \
        --no-qt-gui \
        -- \
        -DCMAKE_USE_OPENSSL=OFF \
        -DBUILD_TESTING=OFF \
        -DCMAKE_BUILD_TYPE=Release
}

src_compile() {
    make "${MAKEJOBS}"
}

src_install() {
    make install
    "${PREFIX}/bin/cmake" --version
}
