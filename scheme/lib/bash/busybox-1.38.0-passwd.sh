# BusyBox 1.38.0 with only its passwd applet, statically linked, for
# privileged-program-service-type (Phase 27 step 5): copied set-user-ID
# root to /run/privileged/bin, it lets people change their own passwords
# (passwd asks for the old one; only root may name another account). With
# one applet, the set-user-ID binary runs passwd whatever name it is
# started by (BusyBox otherwise picks the applet by argv[0]), and
# CONFIG_FEATURE_SUID makes it keep root only for applets that need it. New passwords are hashed with
# SHA-512 crypt ($6$), which PAM's pam_unix reads. The system BusyBox
# (and its recorded R2.12 output) is unchanged.
#
# CC links against the system musl (MUSL); host programs (kconfig, the
# applet table generators) are static. KCONFIG_NOTIMESTAMP keeps the build
# date out of the binary.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname=busybox-1.38.0
    bzip2 -dc "${DISTFILES}/busybox-1.38.0.tar.bz2" | tar -xf -
}

bb_make() {
    make CC="gcc --sysroot=${MUSL}" HOSTCC="${CC}" KCONFIG_NOTIMESTAMP=1 "$@"
}

bb_enable() {
    for symbol in "$@"; do
        test "$(grep -c "^# CONFIG_${symbol} is not set$" .config)" = 1
        sed -i "s/^# CONFIG_${symbol} is not set$/CONFIG_${symbol}=y/" .config
    done
}

src_prepare() {
    # Debian's and Alpine's security fixes (busybox-1.38.0-security.patch).
    patch -p1 < "${base_dir}/busybox-1.38.0-security.patch"
    # BusyBox's Makefile runs /bin/pwd; use the pwd on PATH.
    test "$(grep -c /bin/pwd Makefile)" = 1
    sed -i 's|/bin/pwd|pwd|' Makefile
}

src_configure() {
    bb_make allnoconfig < /dev/null
    # allnoconfig still chooses ash as sh: no shell.
    test "$(grep -c '^CONFIG_SH_IS_ASH=y$' .config)" = 1
    sed -i 's/^CONFIG_SH_IS_ASH=y$/# CONFIG_SH_IS_ASH is not set/' .config
    bb_enable SH_IS_NONE STATIC PASSWD FEATURE_SUID FEATURE_SHADOWPASSWDS USE_BB_CRYPT
    # The options these bring in, at their defaults.
    bb_make oldconfig < /dev/null
    bb_enable USE_BB_CRYPT_SHA
    sed -i 's/^CONFIG_FEATURE_DEFAULT_PASSWD_ALGO=.*/CONFIG_FEATURE_DEFAULT_PASSWD_ALGO="sha512"/' .config
    bb_make oldconfig < /dev/null
    grep -qx 'CONFIG_SH_IS_NONE=y' .config
    grep -qx 'CONFIG_PASSWD=y' .config
    grep -qx 'CONFIG_FEATURE_SUID=y' .config
    grep -qx 'CONFIG_FEATURE_DEFAULT_PASSWD_ALGO="sha512"' .config
}

src_compile() {
    bb_make "${MAKEJOBS}" busybox
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp busybox "${PREFIX}/bin/passwd"
    # passwd is its only applet: BusyBox then runs it whatever name it is
    # started by.
    grep -qx '#define NUM_APPLETS 1' include/applet_tables.h
}
