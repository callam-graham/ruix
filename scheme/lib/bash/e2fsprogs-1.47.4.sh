# e2fsprogs 1.47.4: mke2fs (with -d, to populate a file system from a
# directory) and debugfs, statically linked against the system musl, for
# `ruix image` (Phase 7 R6), and e2fsck, which steelman runs before
# mounting a checked file system (Phase 16). Its own libuuid, libblkid and libss; no NLS,
# FUSE, shared libraries or e2scrub.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=e2fsprogs-1.47.4
    xz -dc "${DISTFILES}/e2fsprogs-1.47.4.tar.xz" | tar --no-same-owner -xf -
}

src_prepare() {
    :
}

src_configure() {
    CC="gcc --sysroot=${MUSL}" CFLAGS="-O2" LDFLAGS="-static" ./configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl \
        --disable-nls \
        --disable-fuse2fs \
        --disable-e2initrd-helper \
        --disable-elf-shlibs \
        --disable-defrag \
        --without-libarchive \
        --with-crond-dir=no \
        --with-systemd-unit-dir=no \
        --with-udev-rules-dir=no
}

src_compile() {
    make -j"${RUIX_BUILD_CORES:-1}" libs
    make -j"${RUIX_BUILD_CORES:-1}" -C misc mke2fs
    make -j"${RUIX_BUILD_CORES:-1}" -C debugfs debugfs
    make -j"${RUIX_BUILD_CORES:-1}" -C e2fsck e2fsck
}

src_install() {
    mkdir -p "${PREFIX}/sbin" "${PREFIX}/etc"
    cp misc/mke2fs debugfs/debugfs e2fsck/e2fsck "${PREFIX}/sbin/"
    cp misc/mke2fs.conf "${PREFIX}/etc/mke2fs.conf"
    "${PREFIX}/sbin/mke2fs" -V
    "${PREFIX}/sbin/e2fsck" -V
}
