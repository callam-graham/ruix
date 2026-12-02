# zlib 1.3.2, static, built by the native GCC 13.4.0 for ruix (Phase 7
# R2.12), for OpenSSH. zlib's configure is not autoconf: it takes neither
# --build/--host nor --disable-nls. Static only, so OpenSSH needs no libz.so
# at run time.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    :
}

src_configure() {
    CC="gcc --sysroot=${MUSL}" ./configure --prefix="${PREFIX}" --static
}

src_compile() {
    make "${MAKEJOBS}"
}

src_install() {
    make install
}
