# BusyBox 1.38.0 for x86_64, built by the native GCC 13.4.0 against the
# system musl, for ruix (Phase 7 R2.12). Replaces the Buildroot-built
# BusyBox seed and the Phase 3 ruix-busybox-build helper, with the same
# configuration (bootstrap/busybox/ruix.config, written to ../busybox.config
# by the recipe): a dynamically linked busybox at bin/busybox.
#
# CC links against the system musl (MUSL); host programs (kconfig, the
# applet table generators) are static. KCONFIG_NOTIMESTAMP keeps the build
# date out of the binary.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=busybox-1.38.0
    bzip2 -dc "${DISTFILES}/busybox-1.38.0.tar.bz2" | tar -xf -
}

src_prepare() {
    # Debian's and Alpine's security fixes (busybox-1.38.0-security.patch).
    patch -p1 < "${base_dir}/busybox-1.38.0-security.patch"
    # BusyBox's Makefile runs /bin/pwd; use the pwd on PATH.
    test "$(grep -c /bin/pwd Makefile)" = 1
    sed -i 's|/bin/pwd|pwd|' Makefile
    cp "${base_dir}/../busybox.config" .config
    chmod u+w .config
}

bb_make() {
    make CC="gcc --sysroot=${MUSL}" HOSTCC="${CC}" KCONFIG_NOTIMESTAMP=1 "$@"
}

src_configure() {
    bb_make oldconfig < /dev/null
}

src_compile() {
    bb_make "${MAKEJOBS}" busybox
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp busybox "${PREFIX}/bin/busybox"
}
