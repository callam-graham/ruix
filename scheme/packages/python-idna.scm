;; idna, the worked example of python-package (python-build-system.scm):
;; a pure-Python library built by its PEP 517 backend (flit-core), its
;; tests run by pytest against the installed package.
;;   ruix build scheme/packages/python-idna.scm --store DIR
;; The hash is the one PyPI lists for the sdist (checked on download).
(import "../lib/python-bootstrap.scm")

(define python-idna
  (python-package "python-idna-3.22" "idna-3.22.tar.gz"
                  "136575f565152762663bf6bd8c7f11b78fc2e31c9b7bc2305c5a7bc61b7788ed"
                  (pypi-url "idna" "idna-3.22.tar.gz")
                  (source-directory "idna-3.22")
                  (python-build-inputs python-flit-core-name)
                  (python-test-inputs python-pytest-name)
                  ;; The property-based tests need Hypothesis, not packaged yet.
                  (test-command "python3 -m pytest --ignore=tests/test_idna_properties.py")))

(module (declarations python-bootstrap python-idna)
        (root "python-idna-3.22" "out"))
