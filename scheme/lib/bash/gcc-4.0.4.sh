# GCC 4.0.4 (C only) built by tcc against musl, for ruix (Phase 7 R2.8).
#
# Adapted from live-bootstrap steps/gcc-4.0.4/pass1.sh (commit a49273cb),
# SPDX-License-Identifier: GPL-3.0-or-later.
#
# ruix changes: the release's pregenerated configure scripts, parser
# (c-parse.c, gengtype-yacc.c, gengtype-lex.c), ucnid.h, plural.c and
# fixincl.x are used instead of regenerating them with autotools, bison,
# flex and perl (a recorded R3 exception); config.sub is binutils 2.30's,
# which knows *-linux-musl (upstream copies automake's). musl and binutils
# are separate store outputs: the compiler finds musl's headers and
# libraries through C_INCLUDE_PATH and LIBRARY_PATH, and as/ld on PATH.

# Only the GCC archive: the step's sources also list automake, which
# upstream uses for config.sub alone.
src_unpack() {
    bzip2 -dc "${DISTFILES}/gcc-core-4.0.4.tar.bz2" | tar -xf -
}

src_prepare() {
    # This is needed for building with TCC
    sed -i 's/ix86_attribute_table\[\]/ix86_attribute_table\[10\]/' gcc/config/i386/i386.c
    # Needed for musl
    sed -i 's/struct siginfo/siginfo_t/' gcc/config/i386/linux-unwind.h

    cp "${base_dir}/../config.sub" config.sub
}

src_configure() {
    mkdir build
    cd build

    for dir in libiberty libcpp gcc; do
        mkdir $dir
        cd $dir
        CC=tcc CFLAGS="-D HAVE_ALLOCA_H" ../../$dir/configure \
            --prefix="${PREFIX}" \
            --libdir="${LIBDIR}" \
            --build="${TARGET}" \
            --target="${TARGET}" \
            --host="${TARGET}" \
            --disable-shared \
            --program-transform-name=
        cd ..
    done
    cd ..

    sed -i 's/C_alloca/alloca/g' libiberty/alloca.c
    sed -i 's/C_alloca/alloca/g' include/libiberty.h
}

src_compile() {
    ln -s . "build/build-${TARGET}"
    mkdir build/gcc/include
    ln -s ../../../gcc/gsyslimits.h build/gcc/include/syslimits.h
    for dir in libiberty libcpp gcc; do
        make "${MAKEJOBS}" -C build/$dir LIBGCC2_INCLUDES=-I"${MUSL_INCDIR}" STMP_FIXINC= MAKEINFO=true
    done
}

src_install() {
    mkdir -p "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.0.4/install-tools/include"
    make -C build/gcc install STMP_FIXINC= DESTDIR="${DESTDIR}" MAKEINFO=true
    mkdir -p "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.0.4/include"
    rm "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.0.4/include/syslimits.h"
    cp  gcc/gsyslimits.h "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.0.4/include/syslimits.h"
}
