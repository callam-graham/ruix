# GCC 4.7.4 (C and C++) built by GCC 4.0.4, for ruix (Phase 7 R2.9).
#
# Adapted from live-bootstrap steps/gcc-4.7.4/pass1.sh (commit a49273cb),
# SPDX-License-Identifier: GPL-3.0-or-later.
#
# ruix changes: live-bootstrap's musl patches are applied, but the
# release's pregenerated configure scripts, Makefile.in files, cfns.h,
# gengtype-lex.c, plural.c and decDPD.h are kept (a recorded R3
# exception) instead of being regenerated with autotools, gperf and flex.
# The one configure.ac change in the musl patches (0005) is supplied as its
# two configure cache answers. automake's dependency-style probe runs
# `env`, which coreutils 5.0 lacks here (live-bootstrap has coreutils 9.4
# by this point), so its answer for GCC, gcc3, is supplied the same way.
# config.sub is binutils 2.30's. The in-tree
# zlib is built instead of a system zlib; LTO, NLS and multilib are off.
# musl, GMP, MPFR and MPC are separate store outputs (MUSL_INCDIR, GMP,
# MPFR, MPC; C_INCLUDE_PATH/LIBRARY_PATH name musl). Each configure runs
# through /bin/sh: the release ships libgcc/configure without its execute
# bit (upstream's top-level configure runs it with $SHELL).

src_unpack() {
    bzip2 -dc "${DISTFILES}/gcc-4.7.4.tar.bz2" | tar -xf -
}

src_prepare() {
    for p in "${patch_dir}"/*.patch; do
        echo "Applying patch: ${p}"
        patch -d.. -Np0 < "${p}"
    done
    cp "${base_dir}/../config.sub" config.sub
    # This libtool merges convenience libraries (libstdc++.a) in `find`
    # order, which is directory order: it differs between filesystems
    # (tmpfs and ext4 builds gave different libstdc++.a). Later libtools
    # sort the list; do the same.
    sed -i 's/-name \\\*\.lo -print | \$NL2SP`/-name \\*.lo -print | sort | $NL2SP`/' ltmain.sh
    grep -q 'print | sort | \$NL2SP' ltmain.sh
}

src_configure() {
    mkdir build
    cd build

    for dir in libiberty libcpp libdecnumber zlib gcc libgcc libstdc++-v3; do
        mkdir $dir
        cd $dir
        gcc_cv_libc_provides_ssp=yes gcc_cv_target_dl_iterate_phdr=yes \
        am_cv_CC_dependencies_compiler_type=gcc3 \
        am_cv_CXX_dependencies_compiler_type=gcc3 \
        /bin/sh ../../$dir/configure \
            --prefix="${PREFIX}" \
            --libdir="${LIBDIR}" \
            --build="${TARGET}" \
            --target="${TARGET}" \
            --host="${TARGET}" \
            --disable-shared \
            --disable-multilib \
            --disable-nls \
            --disable-lto \
            --program-transform-name= \
            --enable-languages=c,c++ \
            --disable-sjlj-exceptions \
            --with-gmp="${GMP}" --with-mpfr="${MPFR}" --with-mpc="${MPC}"
        cd ..
    done
    cd ..
}

src_compile() {
    ln -s . "build/build-${TARGET}"
    for dir in libiberty libcpp libdecnumber zlib gcc; do
        make "${MAKEJOBS}" -C build/$dir LIBGCC2_INCLUDES=-I"${MUSL_INCDIR}" \
            STMP_FIXINC= MAKEINFO=true \
            GMPINC="-I${GMP}/include -I${MPFR}/include -I${MPC}/include" \
            GMPLIBS="-L${MPC}/lib -L${MPFR}/lib -L${GMP}/lib -lmpc -lmpfr -lgmp"
    done

    # host_subdir is necessary because we have slightly different build directory layout
    make "${MAKEJOBS}" -C build/libgcc PATH="${PATH}:../gcc" CC=../gcc/xgcc \
        host_subdir=build CFLAGS="-I../gcc/include -I${MUSL_INCDIR}"

    make "${MAKEJOBS}" -C build/libstdc++-v3 PATH="${PATH}:${PWD}/build/gcc" \
        CXXFLAGS="-I${PWD}/build/gcc/include -I ${MUSL_INCDIR}"
}

src_install() {
    make -C build/gcc install STMP_FIXINC= DESTDIR="${DESTDIR}" MAKEINFO=true
    make -C build/libgcc install DESTDIR="${DESTDIR}" host_subdir=build
    make -C build/libstdc++-v3 install DESTDIR="${DESTDIR}"
    ln -s gcc "${DESTDIR}${PREFIX}/bin/cc"
    cp gcc/gsyslimits.h "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.7.4/include/syslimits.h"

    # Very strange mis-versioning error (upstream)
    if [ -d "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.0.4" ]; then
        mkdir -p "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.7.4/include/"
        mv "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.0.4/include/"* "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.7.4/include/"
        rmdir "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.0.4/include"
        mv "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.0.4/"* "${DESTDIR}${LIBDIR}/gcc/${TARGET}/4.7.4/"
    fi
}
