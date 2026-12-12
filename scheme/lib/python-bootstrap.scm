;; The Python build tools and pytest (Phase 21), bootstrapped for
;; python-package (python-build-system.scm): the build backends the
;; packages after them use (flit-core, setuptools, setuptools-scm,
;; hatchling, poetry-core) and pytest with its dependencies. Each is
;; built from its PyPI sdist (SHA-256 as PyPI lists it, checked on
;; download) by its own backend; the backends with a backend-path
;; (flit-core, setuptools, hatchling, poetry-core) build themselves.
;; Their test suites need pytest, which is built from them, so they are
;; not run here; pytest's dependants run theirs.
(import "python-build-system.scm")

(define %bootstrap-reason "a bootstrap package of pytest, which its test suite needs")

(define python-flit-core-name "python-flit-core-4.2.0")
(define python-packaging-name "python-packaging-26.4")
(define python-pathspec-name "python-pathspec-1.1.1")
(define python-setuptools-name "python-setuptools-84.2.1")
(define python-vcs-versioning-name "python-vcs-versioning-2.6.0")
(define python-setuptools-scm-name "python-setuptools-scm-10.3.4")
(define python-calver-name "python-calver-2025.10.20")
(define python-trove-classifiers-name "python-trove-classifiers-2026.9.21.13")
(define python-pluggy-name "python-pluggy-1.7.0")
(define python-poetry-core-name "python-poetry-core-2.5.0")
(define python-tomlkit-name "python-tomlkit-0.15.3")
(define python-hatchling-name "python-hatchling-1.33.0")
(define python-iniconfig-name "python-iniconfig-2.3.1")
(define python-pygments-name "python-pygments-2.21.0")
(define python-pytest-name "python-pytest-9.2.0")

(define python-flit-core
  (python-package python-flit-core-name "flit_core-4.2.0.tar.gz"
                  "84e4e4d8fdd45ba2613800a3ebc6834de26d47ec9746efc3719f94181137b460"
                  (list "https://files.pythonhosted.org/packages/d3/8b/0370578a456986d6995344967a479dd5c9d4e064681550c2a9594bb58b4a/flit_core-4.2.0.tar.gz")
                  (source-directory "flit_core-4.2.0")
                  (without-tests %bootstrap-reason)))

(define python-packaging
  (python-package python-packaging-name "packaging-26.4.tar.gz"
                  "c4b671c41ddb9bf26e543c37723610d28fb6bf7affc4da17cf048d419d2c062a"
                  (list "https://files.pythonhosted.org/packages/c3/75/ffb1dc0ed12352139fb4ca0e3fde4325a23e3d0f3f40efe89717bc4f557b/packaging-26.4.tar.gz")
                  (source-directory "packaging-26.4")
                  (python-build-inputs python-flit-core-name)
                  (without-tests %bootstrap-reason)))

(define python-pathspec
  (python-package python-pathspec-name "pathspec-1.1.1.tar.gz"
                  "17db5ecd524104a120e173814c90367a96a98d07c45b2e10c2f3919fff91bf5a"
                  (list "https://files.pythonhosted.org/packages/5a/82/42f767fc1c1143d6fd36efb827202a2d997a375e160a71eb2888a925aac1/pathspec-1.1.1.tar.gz")
                  (source-directory "pathspec-1.1.1")
                  (python-build-inputs python-flit-core-name)
                  (without-tests %bootstrap-reason)))

(define python-setuptools
  (python-package python-setuptools-name "setuptools-84.2.1.tar.gz"
                  "3ff8b3b5492a0aa66960f4419365a86b84e013070d4313e4d4a6894f5d64d6bc"
                  (list "https://files.pythonhosted.org/packages/70/b3/c19426f783614d625699a4b247faf628ea9ab1db228674491767b417f9e1/setuptools-84.2.1.tar.gz")
                  (source-directory "setuptools-84.2.1")
                  (without-tests %bootstrap-reason)))

(define python-vcs-versioning
  (python-package python-vcs-versioning-name "vcs_versioning-2.6.0.tar.gz"
                  "22e9159288e2d8bca2fa6f6c31c34c9c66aec157f60e9e526f5d160d2516d60f"
                  (list "https://files.pythonhosted.org/packages/ad/e7/2a691db7d076b75d099fdba1a14cd966931f2aeb591e77f6d22f15097326/vcs_versioning-2.6.0.tar.gz")
                  (source-directory "vcs_versioning-2.6.0")
                  (python-inputs python-packaging-name)
                  (python-build-inputs python-setuptools-name)
                  (without-tests %bootstrap-reason)))

(define python-setuptools-scm
  (python-package python-setuptools-scm-name "setuptools_scm-10.3.4.tar.gz"
                  "a69f28bfc245608781205e912faae437c2b2165773afa4e7b979d77447a69dd2"
                  (list "https://files.pythonhosted.org/packages/85/d8/fc143f88819ccf10ba2388ba86732ee2de193e578234e25a783f6cc14bf7/setuptools_scm-10.3.4.tar.gz")
                  (source-directory "setuptools_scm-10.3.4")
                  (python-inputs python-vcs-versioning-name python-packaging-name python-setuptools-name)
                  (python-build-inputs python-setuptools-name python-vcs-versioning-name)
                  (without-tests %bootstrap-reason)))

(define python-calver
  (python-package python-calver-name "calver-2025.10.20.tar.gz"
                  "c98b376c2424642224d456b2f70c51402343e008c63d204634665e1a2a2835f5"
                  (list "https://files.pythonhosted.org/packages/4a/96/0c57e3e228ffc54074867406b659b197678674f1f0bf600d114965289834/calver-2025.10.20.tar.gz")
                  (source-directory "calver-2025.10.20")
                  (python-build-inputs python-setuptools-name)
                  (without-tests %bootstrap-reason)))

(define python-trove-classifiers
  (python-package python-trove-classifiers-name "trove_classifiers-2026.9.21.13.tar.gz"
                  "0a9ebc8d4e2f3e8a22848c5258033035bec17a3012ac3fea16dbaa764489eb71"
                  (list "https://files.pythonhosted.org/packages/bf/93/af436dfaa845cab5d96f0adbc1e4f3730532d37fa249e4eb796fb1d7fc82/trove_classifiers-2026.9.21.13.tar.gz")
                  (source-directory "trove_classifiers-2026.9.21.13")
                  (python-build-inputs python-setuptools-name python-calver-name)
                  (without-tests %bootstrap-reason)))

(define python-pluggy
  (python-package python-pluggy-name "pluggy-1.7.0.tar.gz"
                  "d1eaa46ebb595891b860ab086b4d09c8588af65ebd4361b8e8f4bb8920b90ba8"
                  (list "https://files.pythonhosted.org/packages/bf/db/7fc19e6f2dc92a966727031389fc2e08b558f0f25eb7403c1119ad4713cd/pluggy-1.7.0.tar.gz")
                  (source-directory "pluggy-1.7.0")
                  (python-build-inputs python-setuptools-name python-setuptools-scm-name)
                  (without-tests %bootstrap-reason)))

(define python-poetry-core
  (python-package python-poetry-core-name "poetry_core-2.5.0.tar.gz"
                  "81d04c9253b19d0604718268d781867c8f7b2128e5b25bbf1e84141eec6b89c4"
                  (list "https://files.pythonhosted.org/packages/42/b5/50f1fda26c4fe5b1d6ce5cdf0391bdfa1ca12fdcb8ad68344d5cf678fc90/poetry_core-2.5.0.tar.gz")
                  (source-directory "poetry_core-2.5.0")
                  (without-tests %bootstrap-reason)))

(define python-tomlkit
  (python-package python-tomlkit-name "tomlkit-0.15.3.tar.gz"
                  "b3c3020ec1a4bd469d12e31fb4da938e7f6ba758cdbec3fd9047db63120eaf81"
                  (list "https://files.pythonhosted.org/packages/c9/85/4a7c68111c057a6498f5bc721ef93b388b420bb31d7020759f18a5f0c2ec/tomlkit-0.15.3.tar.gz")
                  (source-directory "tomlkit-0.15.3")
                  (python-build-inputs python-poetry-core-name)
                  (without-tests %bootstrap-reason)))

(define python-hatchling
  (python-package python-hatchling-name "hatchling-1.33.0.tar.gz"
                  "4c422bd4d554fcff5de5b73e9596f85e41e9f97f7e553d8f7595ecb31a627bef"
                  (list "https://files.pythonhosted.org/packages/7a/f1/e47b937226ae3b093bbd0132eb0b7ee5bfad12c2b5324afd10ae49946b05/hatchling-1.33.0.tar.gz")
                  (source-directory "hatchling-1.33.0")
                  (python-inputs python-packaging-name python-pathspec-name python-pluggy-name python-tomlkit-name python-trove-classifiers-name)
                  (without-tests %bootstrap-reason)))

(define python-iniconfig
  (python-package python-iniconfig-name "iniconfig-2.3.1.tar.gz"
                  "67f4b9c50da0dedf52af349e7749a80a9057a5031199791b906c3bb3ae878960"
                  (list "https://files.pythonhosted.org/packages/01/e1/2069291243c926a2ff1cd706c7f3eeb9b62144bf60f77c9fb9ff2fb26bd3/iniconfig-2.3.1.tar.gz")
                  (source-directory "iniconfig-2.3.1")
                  (python-build-inputs python-setuptools-name python-setuptools-scm-name)
                  (without-tests %bootstrap-reason)))

(define python-pygments
  (python-package python-pygments-name "pygments-2.21.0.tar.gz"
                  "610ca751c9bc2492b38eb9a38a7fbc93edbbb2d7182edaf34e66ae493dee5c8c"
                  (list "https://files.pythonhosted.org/packages/49/2e/ced460408999b33da6b31b0021b0f37d329e202d4169aeb164493778f25b/pygments-2.21.0.tar.gz")
                  (source-directory "pygments-2.21.0")
                  (python-build-inputs python-hatchling-name)
                  (without-tests %bootstrap-reason)))

(define python-pytest
  (python-package python-pytest-name "pytest-9.2.0.tar.gz"
                  "97c4f3b1f3c7414aa36465e09b8220f1d03627993bd51b1282e193753c80557b"
                  (list "https://files.pythonhosted.org/packages/79/42/bb4641652e58dedeac2ec51abc1f8cae4fee4ec63899a0999016229a0f2a/pytest-9.2.0.tar.gz")
                  (source-directory "pytest-9.2.0")
                  (python-inputs python-iniconfig-name python-packaging-name python-pluggy-name python-pygments-name)
                  (python-build-inputs python-setuptools-name python-setuptools-scm-name)
                  (without-tests %bootstrap-reason)))

(define python-bootstrap
  (declarations
   python-flit-core
   python-packaging
   python-pathspec
   python-setuptools
   python-vcs-versioning
   python-setuptools-scm
   python-calver
   python-trove-classifiers
   python-pluggy
   python-poetry-core
   python-tomlkit
   python-hatchling
   python-iniconfig
   python-pygments
   python-pytest))
