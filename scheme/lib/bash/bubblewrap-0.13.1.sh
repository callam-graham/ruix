# Bubblewrap 0.13.1 (bwrap, the build sandbox), statically linked against
# the system musl and libcap (LIBCAP), for ruix (Phase 7 R5). Compiled
# directly, as its meson.build does with SELinux off: meson's only
# generated file is config.h, which then holds just PACKAGE_STRING.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=bubblewrap-0.13.1
    xz -dc "${DISTFILES}/bubblewrap-0.13.1.tar.xz" | tar --no-same-owner -xf -
}

src_prepare() {
    :
}

src_configure() {
    printf '#define PACKAGE_STRING "bubblewrap 0.13.1"\n' > config.h
}

src_compile() {
    gcc --sysroot="${MUSL}" -static -O2 -D_GNU_SOURCE -I. -I"${LIBCAP}/include" \
        -o bwrap bubblewrap.c bind-mount.c network.c utils.c chroot_realpath.c safe_openat.c \
        -L"${LIBCAP}/lib" -lcap
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp bwrap "${PREFIX}/bin/bwrap"
    "${PREFIX}/bin/bwrap" --version
}
