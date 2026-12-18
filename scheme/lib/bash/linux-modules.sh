# Appended to linux-6.12.121.sh for kernels with loadable modules (the
# desktop kernel, Phase 25): bzImage and the modules, installed (stripped)
# under lib/modules/<release>, with kmod's depmod (KMOD) writing
# modules.dep and modules.alias for modprobe.

src_compile() {
    linux_make "${MAKEJOBS}" bzImage modules
}

src_install() {
    cp .config "${PREFIX}/config"
    cp arch/x86/boot/bzImage "${PREFIX}/bzImage"
    release=$(linux_make -s kernelrelease)
    linux_make INSTALL_MOD_PATH="${PREFIX}" INSTALL_MOD_STRIP=1 DEPMOD=true modules_install
    # Links back to the build tree, which is gone.
    rm -f "${PREFIX}/lib/modules/${release}/build" "${PREFIX}/lib/modules/${release}/source"
    "${KMOD}/sbin/depmod" -b "${PREFIX}" "${release}"
    test -s "${PREFIX}/lib/modules/${release}/modules.dep"
}
