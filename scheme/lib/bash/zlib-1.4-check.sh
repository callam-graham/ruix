
# zlib's test suite (Phase 17), for the zlib-1.4-check derivation: appended
# to zlib-1.4.sh, it replaces the install step, so building the check runs
# the tests after an ordinary build. zlib-1.4's own output is unchanged.
src_install() {
    make test
    mkdir -p "${PREFIX}"
    echo "zlib-1.4: make test passed" > "${PREFIX}/check.log"
}
