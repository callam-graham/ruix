# findutils 4.2.33 built by GCC 4.0.4, for ruix (Phase 7 R2.9).
#
# Adapted from live-bootstrap steps/findutils-4.2.33/pass1.sh (commit
# a49273cb), SPDX-License-Identifier: GPL-3.0-or-later.
#
# libtool needs `find` to merge convenience libraries (libstdc++). ruix
# changes: the release's configure and bundled gnulib are used instead of
# re-importing gnulib and running autoreconf; live-bootstrap's patch (an m4
# change forcing the getcwd fallback, for reproducibility) is supplied as
# its configure cache answer.

# Only the findutils archive (the step's sources also list gnulib).
src_unpack() {
    tar -xzf "${DISTFILES}/findutils-4.2.33.tar.gz"
}

src_prepare() {
    :
}

src_configure() {
    # Musl is not recognized, pretend to be uClibc
    gl_cv_func_getcwd_path_max=no \
    ./configure --prefix="${PREFIX}" \
        --build="${TARGET/-musl/-gnu}" \
        --host="${TARGET/-musl/-gnu}" \
        CPPFLAGS="-D__UCLIBC__"
}

src_compile() {
    make "${MAKEJOBS}" MAKEINFO=true
}

src_install() {
    make MAKEINFO=true install
}
