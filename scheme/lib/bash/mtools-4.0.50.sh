# GNU mtools 4.0.50 (mformat, mcopy, mdir: the FAT boot partition), static
# against the system musl, for `ruix image` (Phase 7 R6). The commands are
# links to the one mtools binary, as `make install` makes them.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=mtools-4.0.50
    gzip -dc "${DISTFILES}/mtools-4.0.50.tar.gz" | tar --no-same-owner -xf -
}

src_prepare() {
    :
}

src_configure() {
    CC="gcc --sysroot=${MUSL}" CFLAGS="-O2" LDFLAGS="-static" ./configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl \
        --disable-floppyd \
        --without-x
}

src_compile() {
    make -j"${RUIX_BUILD_CORES:-1}" mtools
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp mtools "${PREFIX}/bin/mtools"
    for tool in mformat mcopy mdir mattrib mmd mtype; do
        ln -s mtools "${PREFIX}/bin/${tool}"
    done
    "${PREFIX}/bin/mtools" --version
}
