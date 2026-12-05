# libcap 2.78, the static library only, for Bubblewrap (Phase 7 R5). Its
# capability-name table is generated from the kernel header libcap ships,
# without gperf; no shared library, PAM module or Go bindings.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=libcap-2.78
    xz -dc "${DISTFILES}/libcap-2.78.tar.xz" | tar --no-same-owner -xf -
}

src_prepare() {
    :
}

src_configure() {
    :
}

src_compile() {
    make -C libcap libcap.a USE_GPERF=no SHARED=no GOLANG=no PAM_CAP=no \
        CC="gcc --sysroot=${MUSL}" BUILD_CC="gcc --sysroot=${MUSL}"
}

src_install() {
    mkdir -p "${PREFIX}/lib" "${PREFIX}/include/sys"
    cp libcap/libcap.a "${PREFIX}/lib/"
    cp libcap/include/sys/capability.h "${PREFIX}/include/sys/"
}
