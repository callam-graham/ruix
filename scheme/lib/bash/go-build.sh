# The Go build system (go-package): go build, go test, offline against the
# pinned modules, with cgo off (static programs). Needs build-common.sh.
# Environment:
#   GO           the Go toolchain (lib/go is its GOROOT)
#   GO_MODULES   lines "<distfile> <escaped module> <version> <mod|zip>":
#                arranged as a module proxy directory, so go checks each
#                against go.sum as it would a download
#   GO_PACKAGES  the packages to build and install ("./...")
#   GO_TEST_PACKAGES  the packages to test ("./...")
#   GO_LDFLAGS   further linker flags

go_proxy() {
    proxy="${base_dir}/../goproxy"
    printf '%s\n' "${GO_MODULES}" | while read -r file escaped version ext; do
        [ -n "${file}" ] || continue
        mkdir -p "${proxy}/${escaped}/@v"
        cp "${DISTFILES}/${file}" "${proxy}/${escaped}/@v/${version}.${ext}"
        printf '{"Version":"%s"}\n' "${version}" > "${proxy}/${escaped}/@v/${version}.info"
    done
    mkdir -p "${proxy}"
}

src_configure() {
    go_proxy
    export PATH="${GO}/lib/go/bin:${PATH}" GOROOT="${GO}/lib/go"
    export GOPROXY="file://${base_dir}/../goproxy" GOSUMDB=off GONOSUMDB= GOFLAGS=-mod=readonly
    export GOTOOLCHAIN=local CGO_ENABLED=0
    export HOME="${base_dir}/../home" GOPATH="${base_dir}/../gopath"
    export GOCACHE="${base_dir}/../gocache" GOMODCACHE="${base_dir}/../gopath/pkg/mod"
    mkdir -p "${HOME}"
    go mod download
}

src_compile() {
    mkdir -p ruix-bin
    go build -trimpath -buildvcs=false -ldflags="-s -w -buildid= ${GO_LDFLAGS}" \
        -o ruix-bin/ ${GO_PACKAGES}
    if ruix_run_tests; then
        go test -short -trimpath -buildvcs=false ${GO_TEST_PACKAGES}
    fi
}

src_install() {
    mkdir -p "${PREFIX}/bin"
    cp ruix-bin/* "${PREFIX}/bin/"
    ruix_finish_install
}
