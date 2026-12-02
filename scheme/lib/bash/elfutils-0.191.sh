# libelf from elfutils 0.191, static, for Linux's objtool, built by the
# native GCC 13.4.0 for ruix (Phase 7 R2.12). Replaces the Alpine libelf
# packages the Phase 3 kernel build imported.
#
# elfutils' configure insists on argp, fts and obstack, which musl lacks
# and libelf does not use: the cache answers below stand in for them, and
# only libelf.a is built (lib/'s helpers, libeu, do need argp), then
# installed with its public headers by hand, so objtool links the archive.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=elfutils-0.191
    bzip2 -dc "${DISTFILES}/elfutils-0.191.tar.bz2" | tar --no-same-owner -xf -
}

src_prepare() {
    :
}

src_configure() {
    ac_cv_search_argp_parse="none required" \
    ac_cv_search_fts_close="none required" \
    ac_cv_search__obstack_free="none required" \
    CC="gcc --sysroot=${MUSL}" \
    CFLAGS="-O2 -I${ZLIB}/include" \
    LDFLAGS="-L${ZLIB}/lib" \
    /bin/sh ./configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl \
        --host=x86_64-unknown-linux-musl \
        --disable-nls \
        --disable-debuginfod \
        --disable-libdebuginfod \
        --without-bzlib --without-lzma --without-zstd
}

src_compile() {
    make "${MAKEJOBS}" -C libelf libelf.a
}

src_install() {
    mkdir -p "${PREFIX}/lib" "${PREFIX}/include"
    cp libelf/libelf.a "${PREFIX}/lib/"
    cp libelf/libelf.h libelf/gelf.h libelf/nlist.h "${PREFIX}/include/"
}
