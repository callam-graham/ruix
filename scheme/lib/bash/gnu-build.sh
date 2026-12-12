# The GNU build system for new packages (scheme/lib/build-system.scm,
# Phases 18-20): configure, make, the test suite, make install, built by
# the glibc GCC (dynamically linked, TRIPLET x86_64-unknown-linux-gnu) or
# R2.12's static musl GCC (TRIPLET x86_64-unknown-linux-musl). Like the
# recorded bootstrap's gnu-x86_64.sh (which stays unchanged), plus the
# test suite, run in the build as Guix's check phase is: a failing test
# fails the package. Environment:
#   SRC_DIR          the unpacked top directory, moved from ../src
#   CONFIGURE_FLAGS  further configure arguments (word-split)
#   MAKE_FLAGS       further arguments to every make run (word-split)
#   PREPARE          shell commands run in the source tree before configure
#   TRIPLET          the build and host system (CC and CXX name the compiler)
#   TEST_TARGET      the make target of the test suite ("check"), or empty
#                    when the recipe gave a reason not to run it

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
    # Pinned to musl's getcwd, so outputs do not depend on the build
    # host's file system (see gnu-x86_64.sh).
    gl_cv_func_getcwd_path_max=yes \
    gl_cv_func_getcwd_succeeds_beyond_4k=yes \
    /bin/sh ./configure \
        --prefix="${PREFIX}" \
        --build="${TRIPLET}" \
        --host="${TRIPLET}" \
        --disable-nls \
        ${CONFIGURE_FLAGS}
}

src_compile() {
    make -j"${RUIX_BUILD_CORES:-1}" ${MAKE_FLAGS}
    if [ -n "${TEST_TARGET}" ]; then
        echo "ruix: running the test suite: make ${TEST_TARGET}"
        make ${MAKE_FLAGS} "${TEST_TARGET}"
    fi
}

src_install() {
    make ${MAKE_FLAGS} install
    # Dynamically linked builds: keep only the RUNPATH directories each
    # file loads libraries from (shrink-runpath, glibc.scm), so the output
    # refers to glibc, say, and not to the whole compiler.
    if [ "${TRIPLET}" = x86_64-unknown-linux-gnu ]; then
        find "${PREFIX}" -type f -exec shrink-runpath {} +
    fi
}
