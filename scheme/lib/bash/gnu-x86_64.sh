# A configure/make/make install package for x86_64, built by the native
# GCC 13.4.0, for ruix (Phase 7 R2.12).
#
# A ruix step, shared by the packages in scheme/lib/tools-x86_64.scm and
# later libraries. The orchestrator unpacks the release tarball; its
# pregenerated files (configure, parsers, man pages) are used as shipped
# (R3 exception). Environment:
#   SRC_DIR          the unpacked top directory, moved from ../src
#   CONFIGURE_FLAGS  further configure arguments (word-split)
#   MAKE_FLAGS       further arguments to both make runs (word-split)
#   PREPARE          shell commands run in the source tree before configure
# CC/CXX come from the recipe: they name the static-only musl as sysroot,
# so programs are static. --build/--host are given because the chain has
# no uname for config.guess.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

src_prepare() {
    if [ -n "${PREPARE}" ]; then
        eval "${PREPARE}"
    fi
}

src_configure() {
    # gnulib's getcwd probes create very deep directory trees, so their
    # results depend on the build host's filesystem (on GitHub's runners
    # they select the replacement getcwd, on the development host musl's).
    # Pinned to musl's getcwd so outputs do not depend on the host.
    gl_cv_func_getcwd_path_max=yes \
    gl_cv_func_getcwd_succeeds_beyond_4k=yes \
    /bin/sh ./configure \
        --prefix="${PREFIX}" \
        --build=x86_64-unknown-linux-musl \
        --host=x86_64-unknown-linux-musl \
        --disable-nls \
        ${CONFIGURE_FLAGS}
}

src_compile() {
    make "${MAKEJOBS}" ${MAKE_FLAGS}
}

src_install() {
    make ${MAKE_FLAGS} install
}
