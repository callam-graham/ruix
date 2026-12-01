# ruix driver for live-bootstrap's bash-era steps (Phase 7 R2).
#
# Sources live-bootstrap's steps/helpers.sh (pinned commit a49273cb,
# GPL-3.0-or-later) for its default_src_* stage functions, then runs one
# step the way its build() does, without live-bootstrap's package
# repository: sources are already linked into DISTFILES and verified by
# the orchestrator, there is no fakeroot (DESTDIR is empty, so installs go
# straight into PREFIX, this derivation's output), and no package
# tarball, checksum or src_apply step. Binaries are not stripped.
#
# Environment: STEPS (live-bootstrap steps/ dir), pkg (step name),
# SCRIPT (pass script inside the step dir), PREFIX, DISTFILES.
# The step directory is a writable copy at the working directory.
set -e
. "${STEPS}/helpers.sh"

default_src_get() {
    :
}
default_src_postprocess() {
    :
}

base_dir="${PWD}"
script_name="${SCRIPT}"
dirname="${pkg}"
if [ -e "${base_dir}/patches-$(basename "${script_name}" .sh)" ]; then
    patch_dir="${base_dir}/patches-$(basename "${script_name}" .sh)"
else
    patch_dir="${base_dir}/patches"
fi
mk_dir="${base_dir}/mk"
files_dir="${base_dir}/files"
DESTDIR=

mkdir build
cd build
if test -e "${base_dir}/${script_name}"; then
    . "${base_dir}/${script_name}"
fi
for build_stage in src_get src_unpack; do
    echo "${pkg}: ${build_stage}"
    call $build_stage
done
cd "${dirname}"
for build_stage in src_prepare src_configure src_compile src_install src_postprocess; do
    echo "${pkg}: ${build_stage}"
    call $build_stage
done
echo "${pkg}: build successful"
