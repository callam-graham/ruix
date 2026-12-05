# NASM 3.01, the assembler Syslinux's BIOS code needs, static against the
# system musl (Phase 7 R6). Only nasm and ndisasm; no documentation.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=nasm-3.01
    xz -dc "${DISTFILES}/nasm-3.01.tar.xz" | tar --no-same-owner -xf -
}

src_prepare() {
    :
}

src_configure() {
    CC="gcc --sysroot=${MUSL}" CFLAGS="-O2" LDFLAGS="-static" ./configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl
}

src_compile() {
    make -j"${RUIX_BUILD_CORES:-1}" nasm ndisasm
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp nasm ndisasm "${PREFIX}/bin/"
    "${PREFIX}/bin/nasm" -v
}
