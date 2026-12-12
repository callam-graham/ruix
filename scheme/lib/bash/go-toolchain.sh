# One rung of the Go bootstrap (go-build-system.scm, Phase 21): Go 1.4,
# the last Go written in C, is compiled by R2.12's GCC; each later Go by
# the one before it (GOROOT_BOOTSTRAP), as Go's own documentation lays
# out. cgo is off, so the Go programs are static and need no C library.
# Installed as lib/go (a GOROOT) and bin/go, bin/gofmt. Environment:
#   GO_BOOTSTRAP  the previous Go's GOROOT, or empty for Go 1.4
#   GO_TESTS      packages whose tests run (go test -short), or empty
#   TESTS_NOT_RUN_BECAUSE  why the tests are not run, or empty

src_unpack() {
    dirname=go
    mv "${base_dir}/../src/${SRC_DIR}" go
}

src_prepare() {
    :
}

src_configure() {
    :
}

src_compile() {
    export CGO_ENABLED=0 GOROOT_FINAL="${PREFIX}/lib/go" GOTOOLCHAIN=local
    export HOME="${base_dir}/../home" GOCACHE="${base_dir}/../gocache"
    # Go 1.4's dist tool would otherwise use /var/tmp.
    export TMPDIR="${base_dir}/../tmp"
    mkdir -p "${HOME}" "${TMPDIR}"
    if [ -n "${GO_BOOTSTRAP}" ]; then
        export GOROOT_BOOTSTRAP="${GO_BOOTSTRAP}"
    else
        export CC="${CC}" CFLAGS="-O2 -fcommon"
    fi
    (cd src && bash ./make.bash)
    if [ -n "${GO_TESTS}" ]; then
        if [ -n "${TESTS_NOT_RUN_BECAUSE}" ]; then
            echo "ruix: not running the test suite: ${TESTS_NOT_RUN_BECAUSE}"
        else
            echo "ruix: running the test suite: go test -short ${GO_TESTS}"
            PATH="${PWD}/bin:${PATH}" GOROOT="${PWD}" go test -short ${GO_TESTS}
        fi
    fi
}

src_install() {
    mkdir -p "${PREFIX}/lib" "${PREFIX}/bin"
    rm -rf pkg/obj "${GOCACHE}"
    cp -R . "${PREFIX}/lib/go"
    ln -s ../lib/go/bin/go "${PREFIX}/bin/go"
    ln -s ../lib/go/bin/gofmt "${PREFIX}/bin/gofmt"
    GOROOT="${PREFIX}/lib/go" "${PREFIX}/bin/go" version
}
