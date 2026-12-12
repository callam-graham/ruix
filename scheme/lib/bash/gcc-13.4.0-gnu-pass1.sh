# GCC 13.4.0, first pass of the glibc toolchain (Phase 20): a C compiler
# targeting x86_64-unknown-linux-gnu with no C library yet (--without-headers,
# --with-newlib), only to build glibc. Built by R2.12's static native GCC
# 13.4.0 (its programs are static against musl); as/ld are R2's native
# binutils, which handle any x86_64 ELF. The programs are named
# x86_64-unknown-linux-gnu-gcc, ... Configuration after Linux From Scratch's
# GCC pass 1.

src_unpack() {
    dirname=gcc-13.4.0
    xz -dc "${DISTFILES}/gcc-13.4.0.tar.xz" | tar --no-same-owner -xf -
    xz -dc "${DISTFILES}/gmp-6.3.0.tar.xz" | tar --no-same-owner -xf -
    xz -dc "${DISTFILES}/mpfr-4.1.1.tar.xz" | tar --no-same-owner -xf -
    gzip -dc "${DISTFILES}/mpc-1.3.1.tar.gz" | tar --no-same-owner -xf -
    mv gmp-6.3.0 gcc-13.4.0/gmp
    mv mpfr-4.1.1 gcc-13.4.0/mpfr
    mv mpc-1.3.1 gcc-13.4.0/mpc
}

src_prepare() {
    # A fixed date for the build's `date > stamp-*` (see gcc-13.4.0-shared.sh).
    mkdir -p "${base_dir}/../shim"
    printf '#!/bin/sh\necho "Thu Jan  1 00:00:00 UTC 1970"\n' > "${base_dir}/../shim/date"
    chmod 755 "${base_dir}/../shim/date"
    PATH="${base_dir}/../shim:${PATH}"
    export PATH
}

src_configure() {
    for tool in ar ranlib nm strip objdump readelf as ld; do
        upper=$(echo "${tool}" | tr a-z A-Z)
        export "${upper}_FOR_TARGET=${NATIVE_BINUTILS}/bin/${tool}"
    done
    mkdir build
    cd build
    am_cv_CC_dependencies_compiler_type=gcc3 \
    CC="gcc --sysroot=${STATIC_MUSL}" \
    CXX="g++ --sysroot=${STATIC_MUSL}" \
    CFLAGS="-O2" CXXFLAGS="-O2" LDFLAGS="-static" \
    /bin/sh ../configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl \
        --host=x86_64-unknown-linux-musl \
        --target=x86_64-unknown-linux-gnu \
        --with-as="${NATIVE_BINUTILS}/bin/as" \
        --with-ld="${NATIVE_BINUTILS}/bin/ld" \
        --with-glibc-version=2.44 \
        --with-newlib \
        --without-headers \
        --enable-languages=c \
        --disable-shared \
        --disable-threads \
        --disable-multilib \
        --disable-nls \
        --disable-lto \
        --disable-plugin \
        --disable-libatomic \
        --disable-libgomp \
        --disable-libquadmath \
        --disable-libssp \
        --disable-libvtv \
        --disable-libstdcxx \
        --disable-libsanitizer \
        --disable-gprofng \
        --disable-decimal-float \
        MAKEINFO=true
    cd ..
}

src_compile() {
    make -j"${RUIX_BUILD_CORES:-1}" -C build all-gcc all-target-libgcc MAKEINFO=true
}

src_install() {
    make -C build install-gcc install-target-libgcc MAKEINFO=true
    "${PREFIX}/bin/x86_64-unknown-linux-gnu-gcc" --version
}
