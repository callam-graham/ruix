
# A GNU package's test suite (build-system.scm's test-target, Phase 18):
# appended to gnu-x86_64.sh for the <name>-check derivation, it replaces
# the install step with `make <TEST_TARGET>` and records the result.
src_install() {
    make ${MAKE_FLAGS} "${TEST_TARGET}"
    mkdir -p "${PREFIX}"
    echo "${pkg}: make ${TEST_TARGET} passed" > "${PREFIX}/check.log"
}
