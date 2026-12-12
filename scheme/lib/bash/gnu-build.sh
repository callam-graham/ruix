# The GNU build system (gnu-package): configure, make, the test suite,
# make install. Needs build-common.sh. Environment:
#   CONFIGURE_FLAGS  further configure arguments (word-split)
#   MAKE_FLAGS       further arguments to every make run (word-split)
#   TEST_TARGET      the make target of the test suite ("check")
#   CONFIGURE_COMMAND  shell run instead of ./configure, when not empty

src_configure() {
    if [ -n "${CONFIGURE_COMMAND}" ]; then
        eval "${CONFIGURE_COMMAND}"
        return
    fi
    # Pinned to musl's getcwd, so outputs do not depend on the build
    # host's file system (see gnu-x86_64.sh).
    gl_cv_func_getcwd_path_max=yes \
    gl_cv_func_getcwd_succeeds_beyond_4k=yes \
    /bin/sh ./configure \
        --prefix="${PREFIX}" \
        --libdir="${PREFIX}/lib" \
        --build="${TRIPLET}" \
        --host="${TRIPLET}" \
        --disable-nls \
        ${CONFIGURE_FLAGS}
}

src_compile() {
    make -j"${RUIX_BUILD_CORES:-1}" ${MAKE_FLAGS}
    if ruix_run_tests; then
        make ${MAKE_FLAGS} "${TEST_TARGET}"
    fi
}

src_install() {
    make ${MAKE_FLAGS} install
    ruix_finish_install
}
