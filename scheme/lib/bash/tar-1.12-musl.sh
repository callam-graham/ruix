# tar 1.12 rebuilt against musl, for ruix (Phase 7 R2.6).
#
# Built with live-bootstrap's steps/tar-1.12 makefile and getdate stub
# (commit a49273cb), SPDX-License-Identifier: GPL-3.0-or-later.
#
# The Mes C library's utime() is a stub, so the kaem-built tar cannot
# restore archive mtimes; extracted trees then carry extraction times and
# make's out-of-date decisions (binutils' info and man pages) vary between
# builds. Against musl, tar restores mtimes. live-bootstrap's
# stat_override.c (a Mes workaround) is not used, and extraction never
# tries to restore owners (see src_prepare).

src_prepare() {
    cp "${mk_dir}/main.mk" Makefile
    cp "${files_dir}/getdate_stub.c" lib/getdate_stub.c
    # Build sandboxes run as uid 0 in a user namespace, where restoring the
    # archive's owners fails; extract as an ordinary user does (tar 1.12
    # has no --no-same-owner).
    sed -i 's/we_are_root = geteuid () == 0;/we_are_root = 0;/' src/extract.c
}

src_compile() {
    # musl has strerror, not sys_errlist. tcc's i386 alloca needs a symbol
    # live-bootstrap's libtcc1 lacks, so tar's own C alloca is used; it
    # compiles to nothing when __GNUC__ is defined, as tcc does.
    tcc -c -U__GNUC__ -I . -I lib -o lib/alloca.o lib/alloca.c
    make -f Makefile CFLAGS="-I . -I lib -DHAVE_STRERROR=1" \
        LIB_SRC="argmatch backupfile error fnmatch ftruncate getdate_stub getopt getopt1 getversion modechange msleep xgetcwd xmalloc xstrdup alloca"
}

src_install() {
    install -D tar "${PREFIX}/bin/tar"
}
