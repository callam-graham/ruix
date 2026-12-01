# GCC 13.4.0, native x86_64-unknown-linux-musl, built by the GCC 10.5 cross
# compiler, for ruix (Phase 7 R2.11).
#
# A ruix step; configuration follows the Phase 6 GCC recipe
# (scheme/packages/gcc.scm) so the outputs can be compared: GMP 6.3.0,
# MPFR 4.1.1 and MPC 1.3.1 in-tree, C and C++, musl as the sysroot
# (MUSL, with headers in /include). The compiler runs on x86_64: the cross
# GCC produces static x86_64 programs, which the host kernel runs, so the
# build is configured as native (build = host = target) and the generator
# programs are built the same way. as/ld are the native binutils
# (NATIVE_BINUTILS). CC and CXX use the static-only musl (STATIC_MUSL) as
# their sysroot, so the compiler's own programs are static (libtool drops
# -static flags). Sources are unpacked by the orchestrator, so
# pregenerated files are used as shipped (R3 exception).

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=gcc-13.4.0
    mv "${base_dir}/../src/gcc-13.4.0" .
    mv "${base_dir}/../src/gmp-6.3.0" gcc-13.4.0/gmp
    mv "${base_dir}/../src/mpfr-4.1.1" gcc-13.4.0/mpfr
    mv "${base_dir}/../src/mpc-1.3.1" gcc-13.4.0/mpc
}

src_prepare() {
    # libstdc++'s makefiles run `date > stamp-*`; coreutils 5.0 here has no
    # date, and the stamps' content is irrelevant, so a fixed-output shim
    # stands in (which also keeps the build tree free of wall-clock time).
    mkdir -p "${base_dir}/../shim"
    printf '#!/bin/sh\necho "Thu Jan  1 00:00:00 UTC 1970"\n' > "${base_dir}/../shim/date"
    chmod 755 "${base_dir}/../shim/date"
    PATH="${base_dir}/../shim:${PATH}"
    export PATH
}

src_configure() {
    mkdir build
    cd build
    am_cv_CC_dependencies_compiler_type=gcc3 \
    am_cv_CXX_dependencies_compiler_type=gcc3 \
    CC="x86_64-unknown-linux-musl-gcc --sysroot=${STATIC_MUSL}" \
    CXX="x86_64-unknown-linux-musl-g++ --sysroot=${STATIC_MUSL}" \
    CFLAGS="-O2" CXXFLAGS="-O2" LDFLAGS="-static" \
    /bin/sh ../configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl \
        --host=x86_64-unknown-linux-musl \
        --target=x86_64-unknown-linux-musl \
        --with-sysroot="${MUSL}" \
        --with-native-system-header-dir=/include \
        --with-as="${NATIVE_BINUTILS}/bin/as" \
        --with-ld="${NATIVE_BINUTILS}/bin/ld" \
        --enable-languages=c,c++ \
        --disable-bootstrap \
        --disable-shared \
        --disable-multilib \
        --disable-nls \
        --disable-lto \
        --disable-plugin \
        --disable-libsanitizer \
        --disable-libssp \
        --disable-gprofng \
        --enable-threads=posix \
        --enable-default-pie=no \
        MAKEINFO=true
    cd ..
}

src_compile() {
    make "${MAKEJOBS}" -C build MAKEINFO=true
}

src_install() {
    make -C build install MAKEINFO=true
}
