# GCC 10.5.0 as an i686 → x86_64-unknown-linux-musl cross compiler, built
# by GCC 4.7.4, for ruix (Phase 7 R2.10).
#
# Adapted from live-bootstrap steps/gcc-10.5.0/pass1.sh (commit a49273cb),
# SPDX-License-Identifier: GPL-3.0-or-later; live-bootstrap builds it as a
# native i686 compiler, ruix as a cross compiler.
#
# The source tree is unpacked by the orchestrator (uniform mtimes, so the
# release's pregenerated configure scripts, Makefile.in files, parsers and
# other generated files are used as shipped: a recorded R3 exception).
# live-bootstrap's patches are applied except fix-autoreconf.patch and
# new-gettext.patch, which only change configure.ac inputs.
#
# GCC_STAGE=1: C only, libgcc only, against the musl headers (SYSROOT);
# enough to build musl. GCC_STAGE=2: C and C++ with libstdc++, against the
# built musl. The host compiler (GCC 4.7.4, i686) gets its musl through
# CC/CXX flags, not C_INCLUDE_PATH/LIBRARY_PATH, which the new cross
# compiler would also read. as/ld are the cross binutils, by absolute path.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=gcc-10.5.0
    mv "${base_dir}/../src/gcc-10.5.0" .
}

src_prepare() {
    for p in includes.patch libgcc-xfmode.patch no-isolate-erroneous-paths-dereference.patch; do
        echo "Applying patch: ${p}"
        patch -d.. -Np0 < "${patch_dir}/${p}"
    done
}

src_configure() {
    if [ "${GCC_STAGE}" = 1 ]; then
        stage_flags="--enable-languages=c --disable-threads --disable-libstdcxx \
            --disable-libatomic --disable-libgomp --disable-libquadmath \
            --disable-libitm --disable-libvtv --disable-decimal-float"
    else
        stage_flags="--enable-languages=c,c++ --enable-threads=posix"
    fi
    mkdir build
    cd build
    am_cv_CC_dependencies_compiler_type=gcc3 \
    am_cv_CXX_dependencies_compiler_type=gcc3 \
    CC="gcc -idirafter ${HOST_MUSL}/include -B${HOST_MUSL_LIBDIR}/" \
    CXX="g++ -idirafter ${HOST_MUSL}/include -B${HOST_MUSL_LIBDIR}/" \
    CFLAGS="-O2" CXXFLAGS="-O2" \
    LDFLAGS="-static -L${HOST_MUSL_LIBDIR}" \
    /bin/sh ../configure \
        --prefix="${PREFIX}" \
        --build=i686-unknown-linux-musl \
        --host=i686-unknown-linux-musl \
        --target=x86_64-unknown-linux-musl \
        --with-sysroot="${SYSROOT}" \
        --with-native-system-header-dir=/include \
        --with-as="${CROSS_BINUTILS}/bin/x86_64-unknown-linux-musl-as" \
        --with-ld="${CROSS_BINUTILS}/bin/x86_64-unknown-linux-musl-ld" \
        --with-gmp="${GMP}" --with-mpfr="${MPFR}" --with-mpc="${MPC}" \
        --disable-bootstrap \
        --disable-shared \
        --disable-multilib \
        --disable-nls \
        --disable-lto \
        --disable-libsanitizer \
        --disable-libssp \
        --disable-sjlj-exceptions \
        ${stage_flags}
    cd ..
}

src_compile() {
    if [ "${GCC_STAGE}" = 1 ]; then
        make "${MAKEJOBS}" -C build all-gcc all-target-libgcc MAKEINFO=true
    else
        make "${MAKEJOBS}" -C build MAKEINFO=true
    fi
}

src_install() {
    if [ "${GCC_STAGE}" = 1 ]; then
        make -C build install-gcc install-target-libgcc MAKEINFO=true
    else
        make -C build install MAKEINFO=true
    fi
}
