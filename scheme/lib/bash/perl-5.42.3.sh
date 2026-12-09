# Perl 5.42.3 for x86_64, static (no dynamic loading: every extension is
# linked in), built by the native GCC 13.4.0 for ruix (Phase 7 R2.12).
#
# A ruix step after live-bootstrap's perl-5.42.3 Configure options, but
# with the release's pregenerated Configure, headers and Unicode tables
# used as shipped (R3 exception) rather than regenerated. config.over pins
# what Configure would otherwise read from the build host (uname,
# hostname, date), so Config.pm is reproducible.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    cat > config.over <<'OVER'
osvers=6.12.121
myuname="linux ruix 6.12.121 x86_64 gnulinux "
cf_time="Thu Jan  1 00:00:00 UTC 1970"
cf_by=ruix
cf_email=ruix@localhost
perladmin=root@localhost
OVER
}

src_configure() {
    /bin/sh ./Configure -des \
        -Dprefix="${PREFIX}" \
        -Dcc="gcc --sysroot=${STATIC_MUSL}" \
        -Dusedl=false \
        -Ddate=':' \
        -Dmyhostname=ruix \
        -Dmaildomain=localhost \
        -Dccflags='-DPERL_BUILD_DATE="null"' \
        -Dman1dir=none -Dman3dir=none
}

src_compile() {
    make "${MAKEJOBS}"
}

src_install() {
    make install
}
