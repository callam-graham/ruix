# musl 1.2.6 for x86_64, for ruix (Phase 7 R2.10).
#
# A ruix step. With MUSL_HEADERS_ONLY=1 only the headers are installed (no
# compiler needed): the sysroot the first cross GCC is configured against.
# Otherwise musl is built by that cross GCC (static and shared). prefix is
# empty, so the output holds include/ and lib/ directly: GCC uses it as a
# sysroot with --with-native-system-header-dir=/include. The dynamic linker
# link lib/ld-musl-x86_64.so.1 points at /lib/libc.so, as installed on a
# ruix system.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=musl-1.2.6
    tar -xzf "${DISTFILES}/musl-1.2.6.tar.gz"
}

src_prepare() {
    # Upstream security fixes since 1.2.6 (musl-1.2.6-security.patch).
    patch -p1 < "${base_dir}/musl-1.2.6-security.patch"
}

src_configure() {
    if [ "${MUSL_HEADERS_ONLY}" = 1 ]; then
        return
    fi
    ./configure \
        --target=x86_64-unknown-linux-musl \
        --prefix= \
        --syslibdir=/lib \
        CROSS_COMPILE=x86_64-unknown-linux-musl- \
        CC=x86_64-unknown-linux-musl-gcc
}

src_compile() {
    if [ "${MUSL_HEADERS_ONLY}" = 1 ]; then
        return
    fi
    make "${MAKEJOBS}"
}

src_install() {
    if [ "${MUSL_HEADERS_ONLY}" = 1 ]; then
        make ARCH=x86_64 prefix= DESTDIR="${PREFIX}" install-headers
    else
        make DESTDIR="${PREFIX}" install
    fi
}
