# Syslinux 6.03, BIOS only, for `ruix image` (Phase 7 R6): the MBR
# (mbr.bin), ldlinux.sys/ldlinux.c32 and the mtools-based installer
# (`syslinux`, which embeds them and writes them to the FAT boot partition
# with mtools), built by GCC 13.4.0 (32-bit code with -m32), NASM and
# Perl, with Buildroot's 24 patches for current toolchains (PATCHES:
# syslinux-6.03-buildroot.patch; among them single PT_LOAD segments for
# binutils >= 2.31, .note.gnu.property and duplicate symbols). The
# archive's prebuilt bios/, efi32/ and efi64/ trees are deleted
# first, so nothing prebuilt is used. Only the subdirectories the image
# needs are built (no gpxe, DOS/Windows installers, memdisk or samples).

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=syslinux-6.03
    xz -dc "${DISTFILES}/syslinux-6.03.tar.xz" | tar --no-same-owner -xf -
}

src_prepare() {
    rm -rf bios efi32 efi64
    patch -p1 < "${base_dir}/syslinux-6.03-buildroot.patch"
    # Host programs are static: build helpers (prepcore) run in the
    # sandbox without a loader, and the installer runs on the host.
    sed -i 's/^LDFLAGS\t = $/LDFLAGS\t = -static/' mtools/Makefile
    grep -q '^LDFLAGS.*= -static$' mtools/Makefile
    # The sandbox has no /bin/pwd.
    sed -i 's#cd $(OBJDIR) \&\& /bin/pwd#cd $(OBJDIR) \&\& pwd#' Makefile
    grep -q 'cd $(OBJDIR) && pwd)' Makefile
    # Of com32, only what ldlinux.c32 needs (cmenu, for one, runs a
    # Python 2 script).
    sed -i 's#^SUBDIRS = libupload tools lib elflink/ldlinux gpllib libutil modules mboot \\$#SUBDIRS = tools lib elflink/ldlinux gpllib libutil#; /^\t  menu samples elflink rosh cmenu hdt gfxboot sysdump lua\/src chain$/d' com32/Makefile
    grep -q '^SUBDIRS = tools lib elflink/ldlinux gpllib libutil$' com32/Makefile
    PATH="${NASM}/bin:${PATH}"
    export PATH
}

src_configure() {
    :
}

syslinux_make() {
    make bios \
        CC="gcc --sysroot=${MUSL}" CC_FOR_BUILD="gcc --sysroot=${MUSL}" \
        LDFLAGS_FOR_BUILD=-static \
        BSUBDIRS="codepage com32 lzo core mbr libinstaller" \
        ISUBDIRS="libinstaller mtools" \
        "$@"
}

src_compile() {
    syslinux_make
}

src_install() {
    mkdir -p "${PREFIX}/bin" "${PREFIX}/share/syslinux"
    cp bios/mtools/syslinux "${PREFIX}/bin/syslinux"
    cp bios/mbr/mbr.bin bios/core/ldlinux.sys bios/com32/elflink/ldlinux/ldlinux.c32 \
        "${PREFIX}/share/syslinux/"
    "${PREFIX}/bin/syslinux" --version || true
}
