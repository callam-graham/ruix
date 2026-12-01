# tcc-0.9.27 with live-bootstrap's patches, against the Mes C library, for
# ruix (Phase 7 R2.5).
#
# Adapted from live-bootstrap steps/tcc-0.9.27/pass2.sh (commit a49273cb),
# SPDX-FileCopyrightText: 2021-2022 Andrius Štikonas <andrius@stikonas.eu>
# SPDX-FileCopyrightText: 2022-23 Samuel Tyler <samuel@samuelt.me>
# SPDX-License-Identifier: GPL-3.0-or-later
#
# The default src_prepare applies steps/tcc-0.9.27/patches (static linking,
# `static` inside array parameters, weak symbols in ar), which musl needs.
# ruix changes: the Mes C library is the kaem-built tcc-0.9.27's lib/mes
# (MES_LIBDIR) and the headers are mes-x86's (MES_INCDIR); the tcc support
# directory is this output's lib/tcc.

src_prepare() {
    default

    touch config.h
}

src_compile() {
    # tcc-0.9.27 is not self-hosting when built with mes, so tcc-0.9.26
    # compiles it, as upstream does.
    tcc-0.9.26 \
        -v \
        -static \
        -o tcc \
        -D TCC_TARGET_I386=1 \
        -D CONFIG_TCCDIR=\""${PREFIX}/lib/tcc"\" \
        -D CONFIG_TCC_CRTPREFIX=\""${MES_LIBDIR}"\" \
        -D CONFIG_TCC_ELFINTERP=\"/mes/loader\" \
        -D CONFIG_TCC_LIBPATHS=\""${MES_LIBDIR}:${PREFIX}/lib/tcc"\" \
        -D CONFIG_TCC_SYSINCLUDEPATHS=\""${MES_INCDIR}"\" \
        -D TCC_LIBGCC=\""${MES_LIBDIR}/libc.a"\" \
        -D CONFIG_TCC_STATIC=1 \
        -D CONFIG_USE_LIBGCC=1 \
        -D TCC_VERSION=\"0.9.27\" \
        -D ONE_SOURCE=1 \
        tcc.c

    tcc-0.9.26 -c -D HAVE_CONFIG_H=1 lib/libtcc1.c
    tcc-0.9.26 -ar cr libtcc1.a libtcc1.o
}

src_install() {
    install -D libtcc1.a "${PREFIX}/lib/tcc/libtcc1.a"
    install -D tcc "${PREFIX}/bin/tcc"
}
