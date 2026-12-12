# The Python build system (python-package): the package's PEP 517 backend
# builds a wheel, ruix-pep517.py installs it, and the test suite runs
# against the installed package (Guix's order). Needs build-common.sh.
# Environment:
#   PYTHON_INPUTS        run-time dependencies (store paths, space-separated):
#                        recorded in the package's ruix-<name>.pth
#   PYTHON_BUILD_INPUTS  the build backend and other build-only packages
#   PYTHON_TEST_INPUTS   test-only packages (pytest)
#   TEST_COMMAND         the test suite ("python3 -m pytest")

python_site() {
    echo "$1/lib/python3.13/site-packages"
}

# The site-packages directories of the given packages and, from their
# ruix-*.pth files, of everything they depend on.
python_closure() {
    for input in "$@"; do
        site="$(python_site "${input}")"
        echo "${site}"
        for pth in "${site}"/ruix-*.pth; do
            [ -e "${pth}" ] && cat "${pth}"
        done
    done | awk '!seen[$0]++'
}

src_configure() {
    :
}

src_compile() {
    PYTHONPATH="$(python_closure ${PYTHON_INPUTS} ${PYTHON_BUILD_INPUTS} | paste -sd:)" \
    SOURCE_DATE_EPOCH=315532800 \
        python3 "${base_dir}/ruix-pep517.py" build ruix-dist
}

src_install() {
    python_closure ${PYTHON_INPUTS} > ruix-deps.txt
    python3 "${base_dir}/ruix-pep517.py" install ruix-dist/*.whl "${PREFIX}" ruix-deps.txt
    ruix_finish_install
    if ruix_run_tests; then
        PYTHONPATH="$( (python_site "${PREFIX}"; python_closure ${PYTHON_INPUTS} ${PYTHON_TEST_INPUTS}) | paste -sd:)" \
        PATH="${PREFIX}/bin:${PATH}" \
            sh -c "${TEST_COMMAND}"
    fi
}
