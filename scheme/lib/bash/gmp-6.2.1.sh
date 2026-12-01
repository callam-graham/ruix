# GMP 6.2.1 built by GCC 4.0.4, for ruix (Phase 7 R2.9).
#
# Adapted from live-bootstrap steps/gmp-6.2.1/pass1.sh (commit a49273cb),
# SPDX-License-Identifier: GPL-3.0-or-later.
# ruix change: the release's configure and Makefile.in are used (no
# autoreconf); the bison/flex outputs that upstream deletes belong to demos
# and tests that are not built.

src_prepare() {
    rm demos/calc/calc.c demos/calc/calc.h demos/calc/calclex.c demos/primes.h
}

src_configure() {
    ./configure \
        --prefix="${PREFIX}" \
        --libdir="${LIBDIR}" \
        --build="${TARGET}" \
        --host="${TARGET}" \
        --disable-shared
}

src_compile() {
    make "${MAKEJOBS}" MAKEINFO=true
}

src_install() {
    make MAKEINFO=true install
}
