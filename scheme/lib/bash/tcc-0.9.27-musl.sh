# tcc-0.9.27 against musl, for ruix (Phase 7 R2.5).
#
# Adapted from live-bootstrap steps/tcc-0.9.27/pass3.sh and pass4.sh
# (commit a49273cb),
# SPDX-FileCopyrightText: 2021-2022 Andrius Štikonas <andrius@stikonas.eu>
# SPDX-FileCopyrightText: 2022-23 Samuel Tyler <samuel@samuelt.me>
# SPDX-License-Identifier: GPL-3.0-or-later
#
# ruix changes: musl is its own store output (MUSL_LIBDIR, MUSL_INCDIR),
# so the compiler's built-in paths name it, and the tcc support directory
# (libtcc1.a) is this output's lib/tcc. TCC_BOOT lists the compilers used
# in turn: each round compiles tcc-musl with the previous compiler, then
# with the new tcc-musl itself, as in pass3. BOOT_LIBTCC1 is the libtcc1.a
# the first compiler links against.

src_prepare() {
    default

    touch config.h
}

src_compile() {
    ln -sf "${BOOT_LIBTCC1}" ./libtcc1.a

    for TCC in ${TCC_BOOT} ./tcc-musl; do
        "${TCC}" \
            -v \
            -static \
            -o tcc-musl \
            -D TCC_TARGET_I386=1 \
            -D CONFIG_TCCDIR=\""${PREFIX}/lib/tcc"\" \
            -D CONFIG_TCC_CRTPREFIX=\""${MUSL_LIBDIR}"\" \
            -D CONFIG_TCC_ELFINTERP=\"/musl/loader\" \
            -D CONFIG_TCC_LIBPATHS=\""${MUSL_LIBDIR}:${PREFIX}/lib/tcc"\" \
            -D CONFIG_TCC_SYSINCLUDEPATHS=\""${MUSL_INCDIR}"\" \
            -D TCC_LIBGCC=\""${MUSL_LIBDIR}/libc.a"\" \
            -D CONFIG_TCC_STATIC=1 \
            -D CONFIG_USE_LIBGCC=1 \
            -D TCC_VERSION=\"0.9.27\" \
            -D ONE_SOURCE=1 \
            -B . \
            tcc.c

        rm -f libtcc1.a
        "${TCC}" -c -D HAVE_CONFIG_H=1 lib/libtcc1.c
        "${TCC}" -ar cr libtcc1.a libtcc1.o
    done
}

src_install() {
    install -D tcc-musl "${PREFIX}/bin/tcc-musl"
    ln -s tcc-musl "${PREFIX}/bin/tcc"
    install -D -m 644 libtcc1.a "${PREFIX}/lib/tcc/libtcc1.a"
}
