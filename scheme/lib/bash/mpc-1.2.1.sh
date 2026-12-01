# MPC 1.2.1 built by GCC 4.0.4, for ruix (Phase 7 R2.9).
#
# Adapted from live-bootstrap steps/mpc-1.2.1/pass1.sh (commit a49273cb),
# SPDX-License-Identifier: GPL-3.0-or-later.
# ruix change: the release's configure is used (no autoreconf).

src_prepare() {
    :
}

src_configure() {
    ./configure \
        --prefix="${PREFIX}" \
        --libdir="${LIBDIR}" \
        --build="${TARGET}" \
        --host="${TARGET}" \
        --with-gmp="${GMP}" \
        --with-mpfr="${MPFR}" \
        --disable-shared
}

src_compile() {
    make "${MAKEJOBS}" MAKEINFO=true
}

src_install() {
    make MAKEINFO=true install
}
