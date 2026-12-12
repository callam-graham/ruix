# glibc 2.44 (Phase 20), the C library of ruix's dynamically linked
# packages, cross-compiled by the first-pass GCC (gcc-13.4.0-gnu-pass1)
# with R2's binutils, Linux 6.12.121's headers and R3's Python. Installed
# into its own store output: the loader is
# ${PREFIX}/lib/ld-linux-x86-64.so.2, and it looks for libraries in
# ${PREFIX}/lib only (programs carry RUNPATHs for the rest). The kernel
# headers are copied into ${PREFIX}/include, so the output is a complete
# sysroot for the glibc GCC; lib64 links to lib for GCC's x86_64 search
# path. Hardening: stack protector (strong), BIND_NOW. There is no C++
# compiler for glibc yet (CXX=false: the environment's g++ is R2's, for
# musl), so glibc skips its C++ test programs.

src_unpack() {
    dirname=glibc-2.44
    xz -dc "${DISTFILES}/glibc-2.44.tar.xz" | tar --no-same-owner -xf -
}

src_prepare() {
    :
}

src_configure() {
    mkdir build
    cd build
    echo "rootsbindir=${PREFIX}/sbin" > configparms
    BUILD_CC="gcc --sysroot=${STATIC_MUSL} -static" \
    CC="x86_64-unknown-linux-gnu-gcc" \
    CXX=false \
    AR="${NATIVE_BINUTILS}/bin/ar" \
    RANLIB="${NATIVE_BINUTILS}/bin/ranlib" \
    AS="${NATIVE_BINUTILS}/bin/as" \
    LD="${NATIVE_BINUTILS}/bin/ld" \
    NM="${NATIVE_BINUTILS}/bin/nm" \
    OBJCOPY="${NATIVE_BINUTILS}/bin/objcopy" \
    OBJDUMP="${NATIVE_BINUTILS}/bin/objdump" \
    READELF="${NATIVE_BINUTILS}/bin/readelf" \
    CFLAGS="-O2" \
    /bin/sh ../configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl \
        --host=x86_64-unknown-linux-gnu \
        --with-headers="${LINUX_HEADERS}/include" \
        --enable-kernel=5.4 \
        --enable-stack-protector=strong \
        --enable-bind-now \
        --disable-werror \
        --disable-nscd \
        --without-selinux \
        libc_cv_slibdir="${PREFIX}/lib" \
        libc_cv_rtlddir="${PREFIX}/lib"
    cd ..
}

src_compile() {
    make -j"${RUIX_BUILD_CORES:-1}" -C build
}

src_install() {
    make -C build install
    # The linker scripts (libc.so, libm.so, ...) name their libraries by
    # absolute path, which ld prefixes with the sysroot when the script is
    # inside it, as it is for the glibc GCC: use plain names, which ld finds
    # on its library search path.
    for script in "${PREFIX}"/lib/*.so; do
        if [ -f "${script}" ] && head -c 64 "${script}" | grep -q "GNU ld script"; then
            sed -i "s|${PREFIX}/lib/||g" "${script}"
            if grep -q "${PREFIX}" "${script}"; then
                echo "absolute path left in ${script}" >&2
                exit 1
            fi
        fi
    done
    cp -R "${LINUX_HEADERS}/include/." "${PREFIX}/include/"
    ln -s lib "${PREFIX}/lib64"
    test -e "${PREFIX}/lib/ld-linux-x86-64.so.2"
    test -e "${PREFIX}/lib/libc.so.6"
}
