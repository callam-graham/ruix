# Shared by the build systems of scheme/lib/build-system.scm (Phases
# 18-21), prepended to each one's script. Environment:
#   SRC_DIR                the unpacked top directory, moved from ../src
#   PREPARE                shell commands run in the source tree first
#   TESTS_NOT_RUN_BECAUSE  why the test suite is not run, or empty
#   TRIPLET                x86_64-unknown-linux-gnu (dynamic, glibc) or
#                          x86_64-unknown-linux-musl (static)
#   RUNPATH                glibc builds: the directories outputs may load
#                          libraries from (colon-separated)
#   POST_INSTALL           shell commands run after installation
# The recipe's patches are ${base_dir}/patches/NN.patch.

src_unpack() {
    # build.sh enters "${dirname}" after unpacking.
    dirname="${SRC_DIR}"
    mv "${base_dir}/../src/${SRC_DIR}" .
}

# Points the interpreter lines of executable files (#!/usr/bin/env
# python3, #!/usr/bin/perl -w) at the interpreters on PATH, which are in
# the store, as Guix's patch-shebangs phases do; /bin/sh stays. Run on the
# source tree before configuring and on the output after installing.
ruix_patch_shebangs() {
    find "$1" -type f -perm -u+x | while IFS= read -r file; do
        IFS= read -r first < "${file}" 2>/dev/null || continue
        case "${first}" in
            '#!'*) ;;
            *) continue ;;
        esac
        set -- ${first#\#!}
        [ $# -gt 0 ] || continue
        command=$1
        shift
        if [ "${command}" = /usr/bin/env ] && [ $# -gt 0 ]; then
            command=$1
            shift
        fi
        case "${command}" in
            /bin/sh | /ruix/store/*) continue ;;
        esac
        found=$(command -v "${command##*/}") || continue
        case "${found}" in
            /*) ;;
            *) continue ;;
        esac
        rest="$*"
        sed -i "1s|.*|#!${found}${rest:+ ${rest}}|" "${file}"
        echo "ruix: ${file}: interpreter ${found}"
    done
}

ruix_prepare() {
    ruix_patch_shebangs .
    for p in "${base_dir}"/patches/*.patch; do
        [ -e "${p}" ] || continue
        echo "ruix: applying patch $(basename "${p}")"
        patch -p1 --no-backup-if-mismatch -i "${p}"
    done
    if [ -n "${PREPARE}" ]; then
        eval "${PREPARE}"
    fi
}

src_prepare() {
    ruix_prepare
}

# Whether to run the test suite (says why not, otherwise).
ruix_run_tests() {
    if [ -n "${TESTS_NOT_RUN_BECAUSE}" ]; then
        echo "ruix: not running the test suite: ${TESTS_NOT_RUN_BECAUSE}"
        return 1
    fi
    echo "ruix: running the test suite"
}

# Removes debug information from installed ELF files and archives, as
# Guix's strip phase does: it names the compiler's and libraries' header
# directories, which would put the compiler in the closure.
ruix_strip_debug() {
    find "$1" -type f | while IFS= read -r file; do
        case "$(head -c 4 "${file}" | od -An -c | tr -d ' ')" in
            '177ELF' | '!<ar')
                chmod u+w "${file}"
                strip --strip-debug "${file}" 2>/dev/null || true
                ;;
        esac
    done
}

# After installation: the recipe's commands, then, in dynamically linked
# builds, keep only the RUNPATH directories each file loads libraries from
# (shrink-runpath, glibc.scm), so the output refers to glibc, say, and not
# to the whole compiler.
ruix_finish_install() {
    if [ -n "${POST_INSTALL}" ]; then
        eval "${POST_INSTALL}"
    fi
    ruix_patch_shebangs "${PREFIX}"
    ruix_strip_debug "${PREFIX}"
    if [ "${TRIPLET}" = x86_64-unknown-linux-gnu ]; then
        find "${PREFIX}" -type f -exec shrink-runpath {} +
    fi
}

