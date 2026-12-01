# musl 1.1.24 built by tcc, for ruix (Phase 7 R2.5).
#
# Adapted from live-bootstrap steps/musl-1.1.24/pass1.sh, pass2.sh and
# pass3.sh (commit a49273cb),
# SPDX-FileCopyrightText: 2021-22 Andrius Štikonas <andrius@stikonas.eu>
# SPDX-FileCopyrightText: 2021-22 Samuel Tyler <samuel@samuelt.me>
# SPDX-License-Identifier: GPL-3.0-or-later
#
# MUSL_DISABLE_CTYPE=1 applies the pass1/pass2 workaround for tools linked
# against the Mes C library, which cannot regenerate musl's ctype and iconv
# tables; pass3 (tools linked against musl) builds them. The sandbox
# already has /dev, so configure's /dev/null handling is not needed.

src_prepare() {
    default

    if [ "${MUSL_DISABLE_CTYPE}" = 1 ]; then
        patch -Np1 -i ../../files/disable_ctype_headers.patch
        rm src/ctype/iswalpha.c src/ctype/iswalnum.c src/ctype/iswctype.c \
            src/ctype/towctrans.c
        rm include/iconv.h src/locale/iconv.c src/locale/iconv_close.c
    fi

    # tcc does not support complex types
    rm -rf src/complex
}

src_configure() {
    CC=tcc ./configure \
      --host=i386 \
      --disable-shared \
      --prefix="${PREFIX}" \
      --libdir="${LIBDIR}" \
      --includedir="${PREFIX}/include/"
}

src_compile() {
    make "${MAKEJOBS}" CROSS_COMPILE= AR="tcc -ar" RANLIB=true CFLAGS="-DSYSCALL_NO_TLS"
}
