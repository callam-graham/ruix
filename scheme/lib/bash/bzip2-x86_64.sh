# bzip2 1.0.8 for x86_64, built by the native GCC 13.4.0, for ruix
# (Phase 7 R2.12). bzip2 has no configure script; the Makefile's `all`
# target also runs the test suite, so the programs are named instead.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    :
}

src_configure() {
    :
}

src_compile() {
    make "${MAKEJOBS}" CC="${CC}" AR=ar RANLIB=ranlib CFLAGS="${CFLAGS} -D_FILE_OFFSET_BITS=64" \
        libbz2.a bzip2 bzip2recover
}

src_install() {
    make CC="${CC}" PREFIX="${PREFIX}" install
}
