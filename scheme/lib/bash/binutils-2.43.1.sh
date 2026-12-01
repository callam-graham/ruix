# binutils 2.43.1 for x86_64-unknown-linux-musl, for ruix (Phase 7 R2.10).
#
# A ruix step (live-bootstrap has no binutils 2.43.1 step). The source tree
# is unpacked by the orchestrator (uniform mtimes, so make never regenerates
# the release's pregenerated files) and moved into place. With
# HOST=i686-unknown-linux-musl this is the cross toolchain for the x86_64
# GCC; with HOST=x86_64-unknown-linux-musl, the native one for the final
# GCC 13 (built by the cross GCC, linked statically).

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=binutils-2.43.1
    mv "${base_dir}/../src/binutils-2.43.1" .
}

src_prepare() {
    :
}

src_configure() {
    mkdir build
    cd build
    ../configure \
        --prefix="${PREFIX}" \
        --build="${HOST}" \
        --host="${HOST}" \
        --target=x86_64-unknown-linux-musl \
        --disable-nls \
        --disable-werror \
        --disable-gprofng \
        --disable-gdb --disable-gdbserver --disable-sim \
        --disable-plugins \
        --enable-deterministic-archives \
        --with-sysroot=/ \
        MAKEINFO=true
    cd ..
}

src_compile() {
    make "${MAKEJOBS}" -C build MAKEINFO=true
}

src_install() {
    make -C build install MAKEINFO=true
}
