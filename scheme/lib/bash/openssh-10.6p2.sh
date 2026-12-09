# OpenSSH 10.6p2, built by the native GCC 13.4.0 against the system musl,
# static zlib and static libcrypto (OpenSSL 3.5.10), for ruix (Phase 7
# R2.12). Same configuration and installed programs as the Phase 5 image's
# OpenSSH (the ruix-openssh-ssl-build helper), except that libcrypto is
# linked in rather than a libcrypto.so.3 in the profile: installed paths
# under /usr and /etc/ssh, debug info stripped. Since OpenSSH 10.0, sshd
# runs authentication in a separate program, sshd-auth, next to
# sshd-session (SshdAuthPath).

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    :
}

src_configure() {
    CC="gcc --sysroot=${MUSL}" /bin/sh ./configure \
        --prefix=/usr \
        --sysconfdir=/etc/ssh \
        --build=x86_64-unknown-linux-musl \
        --host=x86_64-unknown-linux-musl \
        --with-ssl-dir="${OPENSSL}" \
        --without-pam \
        --disable-strip \
        --with-zlib="${ZLIB}"
}

src_compile() {
    make "${MAKEJOBS}" ssh sshd sshd-session sshd-auth ssh-keygen
}

src_install() {
    strip --strip-debug ssh sshd sshd-session sshd-auth ssh-keygen
    mkdir -p "${PREFIX}/bin" "${PREFIX}/sbin" "${PREFIX}/libexec"
    cp ssh ssh-keygen "${PREFIX}/bin/"
    cp sshd "${PREFIX}/sbin/"
    cp sshd-session sshd-auth "${PREFIX}/libexec/"
}
