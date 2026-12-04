# GCC 13.4.0 with shared target libraries (libgcc_s.so, libstdc++.so), built
# by the static-only native GCC 13.4.0, for ruix (Phase 7 R4).
#
# rustc from x.py is dynamically linked (on musl, with crt-static off),
# links LLVM's C++ into librustc_driver.so and unwinds through libgcc_s;
# the R2.11 GCC has only static, non-PIC target libraries. Configuration
# as gcc-13.4.0.sh, except: --enable-shared; the sysroot is the system
# musl (MUSL), whose libc.so the target libraries link against; the
# compiler's own programs are still static (STATIC_MUSL, LDFLAGS=-static);
# the shared target libraries get a RUNPATH to their own lib64, so
# libstdc++.so finds libgcc_s.so.1 (and the ELF audit can resolve it);
# as/ld are the native binutils (NATIVE_BINUTILS); make runs with
# RUIX_BUILD_CORES jobs. Sources are unpacked by the orchestrator, so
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
    # libstdc++'s makefiles run `date > stamp-*`: a fixed-output shim keeps
    # wall-clock time out of the build tree.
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
    CC="gcc --sysroot=${STATIC_MUSL}" \
    CXX="g++ --sysroot=${STATIC_MUSL}" \
    CFLAGS="-O2" CXXFLAGS="-O2" LDFLAGS="-static" \
    LDFLAGS_FOR_TARGET="-Wl,-rpath,${PREFIX}/lib64" \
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
        --enable-shared \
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
    make -j"${RUIX_BUILD_CORES:-1}" -C build MAKEINFO=true
}

src_install() {
    make -C build install MAKEINFO=true
    test -e "${PREFIX}/lib64/libstdc++.so" || test -e "${PREFIX}/lib/libstdc++.so"
    test -e "${PREFIX}/lib64/libgcc_s.so.1" || test -e "${PREFIX}/lib/libgcc_s.so.1"
}
