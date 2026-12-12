# The CMake build system (cmake-package): cmake with Unix Makefiles, make,
# ctest, cmake --install. Needs build-common.sh. Environment:
#   CONFIGURE_FLAGS  further cmake arguments (-DNAME=VALUE, word-split)

src_configure() {
    # Installed files get RUNPATH (the glibc build's library directories;
    # trimmed after installation); CMake replaces its build-tree RUNPATH
    # with it on installation. Libraries go to lib, not lib64.
    cmake -S . -B ruix-build -G "Unix Makefiles" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX="${PREFIX}" \
        -DCMAKE_INSTALL_LIBDIR=lib \
        -DCMAKE_INSTALL_RPATH="$(printf '%s' "${RUNPATH}" | tr ':' ';')" \
        -DCMAKE_C_FLAGS="${CFLAGS} ${CPPFLAGS}" \
        -DCMAKE_CXX_FLAGS="${CXXFLAGS} ${CPPFLAGS}" \
        -DBUILD_TESTING=ON \
        ${CONFIGURE_FLAGS}
}

src_compile() {
    cmake --build ruix-build -j"${RUIX_BUILD_CORES:-1}"
    if ruix_run_tests; then
        ctest --test-dir ruix-build --output-on-failure -j"${RUIX_BUILD_CORES:-1}"
    fi
}

src_install() {
    cmake --install ruix-build
    ruix_finish_install
}
