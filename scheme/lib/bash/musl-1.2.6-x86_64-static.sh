# musl 1.2.6 for x86_64, static only, for ruix (Phase 7 R2.11).
#
# Built like musl-1.2.6-x86_64.sh but with --disable-shared. The native
# x86_64 binutils and GCC 13 are compiled with --sysroot pointing here, so
# every program they link is static (libtool drops -static flags, and the
# default sysroot has libc.so).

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
        --disable-shared \
        CROSS_COMPILE=x86_64-unknown-linux-musl- \
        CC=x86_64-unknown-linux-musl-gcc
}

src_compile() {
    make "${MAKEJOBS}"
}

src_install() {
    make DESTDIR="${PREFIX}" install
}
