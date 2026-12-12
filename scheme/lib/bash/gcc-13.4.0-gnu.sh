# GCC 13.4.0 targeting glibc (Phase 20): the C and C++ compiler of ruix's
# dynamically linked packages. Its own programs are static against musl
# (built by R2's GCC); what it compiles links against glibc 2.44 (GLIBC,
# which is its sysroot) and its own shared libgcc_s and libstdc++.
#   - The program interpreter it puts in executables is glibc's, by store
#     path (GLIBC_DYNAMIC_LINKER64 patched, as Guix does).
#   - Every dynamically linked program and library it links gets RUNPATHs
#     to glibc's and its own libraries (a specs file in its library
#     directory, which GCC reads by itself, adds them to the link; a cross
#     compiler's target libraries are in
#     ${PREFIX}/x86_64-unknown-linux-gnu/lib64), so they are found at run
#     time without /etc/ld.so.cache or LD_LIBRARY_PATH. Its own target
#     libraries get the same RUNPATHs (LDFLAGS_FOR_TARGET).
#   - Hardening: position-independent executables and the stack
#     protector by default.
# The programs are named x86_64-unknown-linux-gnu-gcc, ...; bin/gcc, g++,
# cc and c++ link to them.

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
    mkdir -p "${base_dir}/../shim"
    printf '#!/bin/sh\necho "Thu Jan  1 00:00:00 UTC 1970"\n' > "${base_dir}/../shim/date"
    chmod 755 "${base_dir}/../shim/date"
    PATH="${base_dir}/../shim:${PATH}"
    export PATH
    test "$(grep -c '^#define GLIBC_DYNAMIC_LINKER64 "/lib64/ld-linux-x86-64.so.2"$' gcc/config/i386/linux64.h)" = 1
    sed -i "s|^#define GLIBC_DYNAMIC_LINKER64 \"/lib64/ld-linux-x86-64.so.2\"$|#define GLIBC_DYNAMIC_LINKER64 \"${GLIBC}/lib/ld-linux-x86-64.so.2\"|" \
        gcc/config/i386/linux64.h
}

src_configure() {
    for tool in ar ranlib nm strip objdump readelf as ld; do
        upper=$(echo "${tool}" | tr a-z A-Z)
        export "${upper}_FOR_TARGET=${NATIVE_BINUTILS}/bin/${tool}"
    done
    mkdir build
    cd build
    am_cv_CC_dependencies_compiler_type=gcc3 \
    am_cv_CXX_dependencies_compiler_type=gcc3 \
    CC="gcc --sysroot=${STATIC_MUSL}" \
    CXX="g++ --sysroot=${STATIC_MUSL}" \
    CFLAGS="-O2" CXXFLAGS="-O2" LDFLAGS="-static" \
    LDFLAGS_FOR_TARGET="-Wl,-rpath,${PREFIX}/x86_64-unknown-linux-gnu/lib64 -Wl,-rpath,${GLIBC}/lib" \
    /bin/sh ../configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl \
        --host=x86_64-unknown-linux-musl \
        --target=x86_64-unknown-linux-gnu \
        --with-sysroot="${GLIBC}" \
        --with-native-system-header-dir=/include \
        --with-as="${NATIVE_BINUTILS}/bin/as" \
        --with-ld="${NATIVE_BINUTILS}/bin/ld" \
        --enable-languages=c,c++ \
        --enable-shared \
        --enable-threads=posix \
        --enable-default-pie \
        --enable-default-ssp \
        --disable-bootstrap \
        --disable-multilib \
        --disable-nls \
        --disable-lto \
        --disable-plugin \
        --disable-libsanitizer \
        --disable-gprofng \
        MAKEINFO=true
    cd ..
}

src_compile() {
    make -j"${RUIX_BUILD_CORES:-1}" -C build MAKEINFO=true
}

src_install() {
    make -C build install MAKEINFO=true
    # The RUNPATHs of everything it links dynamically: appended to the
    # link spec of a specs file next to libgcc, read on every run.
    gcc="${PREFIX}/bin/x86_64-unknown-linux-gnu-gcc"
    specs="$(dirname "$("${gcc}" -print-libgcc-file-name)")/specs"
    "${gcc}" -dumpspecs > "${specs}"
    sed -i "/^\*link:\$/{n;s|\$| %{!static:%{!static-pie:-rpath ${PREFIX}/x86_64-unknown-linux-gnu/lib64 -rpath ${GLIBC}/lib}}|}" "${specs}"
    grep -q -- "-rpath ${GLIBC}/lib" "${specs}"
    for tool in gcc g++ cpp; do
        ln -s "x86_64-unknown-linux-gnu-${tool}" "${PREFIX}/bin/${tool}"
    done
    ln -s x86_64-unknown-linux-gnu-gcc "${PREFIX}/bin/cc"
    ln -s x86_64-unknown-linux-gnu-g++ "${PREFIX}/bin/c++"
    # A cross compiler's target libraries are in its tool directory.
    test -e "${PREFIX}/x86_64-unknown-linux-gnu/lib64/libstdc++.so.6"
    test -e "${PREFIX}/x86_64-unknown-linux-gnu/lib64/libgcc_s.so.1"
}
