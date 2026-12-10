# Linux 6.12.121 for x86_64, for ruix (Phase 7 R2.12), built by the native
# GCC 13.4.0. Replaces the Phase 3 ruix-linux-config and ruix-linux-build
# helpers. With LINUX_STAGE=config the output is share/linux/config, the
# x86_64_defconfig configuration plus CONFIG_USER_NS; otherwise that configuration
# (LINUX_CONFIG) is brought up to date with olddefconfig and bzImage is
# built, installed as bzImage.
#
# Host programs (kconfig, objtool, extract-cert ...) are static, linked
# against the system musl (MUSL), whose include/ has the Linux UAPI headers
# some of them need. A pkg-config shim answers for libelf (ELF, with
# zlib, ZLIB) and libcrypto (OPENSSL). The source is unpacked here from
# DISTFILES. KBUILD_BUILD_* pin the version banner.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=linux-6.12.121
    xz -dc "${DISTFILES}/linux-6.12.121.tar.xz" | tar --no-same-owner -xf -
}

src_prepare() {
    shim="${base_dir}/../shim"
    mkdir -p "${shim}"
    cat > "${shim}/pkg-config" <<SHIM
#!/bin/sh
cflags=; libs=; pkg=
for arg in "\$@"; do
    case "\$arg" in
    --cflags) cflags=1 ;;
    --libs) libs=1 ;;
    --*) ;;
    *) pkg="\$arg" ;;
    esac
done
case "\$pkg" in
libelf) c="-I${ELF}/include -I${ZLIB}/include"; l="-L${ELF}/lib -lelf -L${ZLIB}/lib -lz" ;;
libcrypto) c="-I${OPENSSL}/include"; l="-L${OPENSSL}/lib -lcrypto" ;;
*) exit 1 ;;
esac
out=
test -n "\$cflags" && out="\$c"
test -n "\$libs" && out="\$out \$l"
echo \$out
SHIM
    chmod 755 "${shim}/pkg-config"
    PATH="${shim}:${PATH}"
    export PATH
    export KBUILD_BUILD_TIMESTAMP="1970-01-01 00:00:01 UTC"
    export KBUILD_BUILD_USER=ruix
    export KBUILD_BUILD_HOST=ruix
    export KBUILD_BUILD_VERSION=1
}

linux_make() {
    make ARCH=x86_64 HOSTCC="gcc --sysroot=${MUSL} -static" HOSTPKG_CONFIG=pkg-config "$@"
}

src_configure() {
    if [ "${LINUX_STAGE}" = config ]; then
        linux_make x86_64_defconfig
        # ruix's additions to x86_64_defconfig. Unprivileged user
        # namespaces: the daemon builds in Bubblewrap sandboxes as its
        # own account (Phase 14).
        echo 'CONFIG_USER_NS=y' >> .config
        linux_make olddefconfig
        grep -qx 'CONFIG_USER_NS=y' .config
    else
        cp "${LINUX_CONFIG}/share/linux/config" .config
        chmod u+w .config
        linux_make olddefconfig
    fi
}

src_compile() {
    if [ "${LINUX_STAGE}" != config ]; then
        linux_make "${MAKEJOBS}" bzImage
    fi
}

src_install() {
    if [ "${LINUX_STAGE}" = config ]; then
        mkdir -p "${PREFIX}/share/linux"
        cp .config "${PREFIX}/share/linux/config"
    else
        cp .config "${PREFIX}/config"
        cp arch/x86/boot/bzImage "${PREFIX}/bzImage"
    fi
}
