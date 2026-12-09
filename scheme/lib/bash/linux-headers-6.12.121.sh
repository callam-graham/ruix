# Linux 6.12.121 user-space API headers for x86_64, for ruix (Phase 7
# R2.12). Replaces the Phase 3 ruix-linux-headers helper: `make headers`
# (host programs built by the native GCC 13.4.0, static), then every
# generated .h under usr/include is copied to include/ (headers_install
# would need rsync). The source is unpacked here from DISTFILES rather than
# by the orchestrator: the tree is large and never needs to be in the store.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=linux-6.12.121
    xz -dc "${DISTFILES}/linux-6.12.121.tar.xz" | tar -xf -
}

src_prepare() {
    :
}

src_configure() {
    :
}

src_compile() {
    make "${MAKEJOBS}" ARCH=x86_64 HOSTCC="${CC}" headers
}

src_install() {
    cd usr/include
    find . -name '*.h' -type f | sort | while read -r header; do
        mkdir -p "${PREFIX}/include/$(dirname "${header}")"
        cp "${header}" "${PREFIX}/include/${header}"
    done
    test -f "${PREFIX}/include/linux/version.h"
}
