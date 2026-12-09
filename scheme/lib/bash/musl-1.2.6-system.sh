# musl 1.2.6, the system C library, rebuilt by the native GCC 13.4.0, for
# ruix (Phase 7 R2.12). Replaces the Phase 3 musl built with the Buildroot
# SDK (and its musl-loader seed). Laid out like musl-1.2.6-x86_64 (prefix
# empty, so include/ and lib/ at the top, and usable as a GCC sysroot);
# lib/ld-musl-x86_64.so.1 points at /lib/libc.so, as installed on a ruix
# system. The Linux API headers (LINUX_HEADERS) are copied into include/,
# without replacing any of musl's, so that the output is a complete
# sysroot, as the Buildroot SDK's was.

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
    ./configure \
        --target=x86_64-unknown-linux-musl \
        --prefix= \
        --syslibdir=/lib \
        CC=gcc AR=ar RANLIB=ranlib
}

src_compile() {
    make "${MAKEJOBS}"
}

src_install() {
    make DESTDIR="${PREFIX}" install
    cp -R -n "${LINUX_HEADERS}/include/." "${PREFIX}/include/"
    test -f "${PREFIX}/include/linux/kd.h"
}
