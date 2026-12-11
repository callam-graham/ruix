;; Phase 2's deliberately small, deterministic declaration language.
;; Constructors return tagged immutable lists consumed by the Rust boundary.
(define (string-field who value)
  (if (string? value) value (error (string-append who ": expected a string"))))
(define (list-field who value)
  (if (list? value) value (error (string-append who ": expected a list"))))
(define (origin name hash)
  (list "origin" (string-field "origin name" name) (string-field "origin sha256" hash)))
(define (seed-input label source)
  (list "seed-input" (string-field "input label" label) (string-field "origin" source)))
(define (package-input label source output)
  (list "package-input" (string-field "input label" label) (string-field "package" source) (string-field "output" output)))
(define (derivation-input label id output)
  (list "derivation-input" (string-field "input label" label) (string-field "derivation id" id) (string-field "output" output)))
(define (environment key value)
  (list "environment" (string-field "environment key" key) (string-field "environment value" value)))
(define (ordinary-output name) (list "ordinary-output" (string-field "output" name)))
(define (fixed-output name hash)
  (list "fixed-output" (string-field "output" name) (string-field "sha256" hash)))
(define (derivation builder path args env inputs outputs)
  (list "derivation" (string-field "builder" builder) (string-field "builder path" path)
        (list-field "arguments" args) (list-field "environment" env)
        (list-field "inputs" inputs) (list-field "outputs" outputs)))
(define (package name system recipe)
  (list "package" (string-field "package name" name) (string-field "system" system) recipe))
(define (root name output) (list "root" (string-field "root package" name) (string-field "root output" output)))
;; Phase 17: `new` replaces `old` (equally long names, the same outputs):
;; every root whose run-time closure holds `old` is grafted onto `new`
;; after building, without rebuilding the dependants.
(define (replacement old new)
  (list "replacement" (string-field "replaced package" old) (string-field "replacement" new)))
;; Phase 17: how vulnerability databases know a package, as a CPE 2.3
;; name, for `ruix lint --cve` and `ruix system describe --cve`.
(define (security-identity package cpe)
  (list "security-identity" (string-field "package" package) (string-field "CPE name" cpe)))
(define (text-file name system builder text)
  (package name system
    (derivation "seed" "self" (list "write-out" (string-field "text" text)) (list)
      (list (seed-input "seed" builder)) (list (ordinary-output "out")))))
(define (copy-file name system builder source)
  (package name system
    (derivation "seed" "self" (list "copy-in") (list)
      (list (seed-input "seed" builder) (package-input "a" source "out"))
      (list (ordinary-output "out")))))
(define (module . declarations) (cons "module" declarations))
;; This helper is itself an explicit static seed; unpacking runs as an ordinary
;; offline derivation with the archive and executable mounted as declared inputs.
(define (unpack-source name system unpacker source format)
  (package name system
    (derivation "unpacker" "self" (list (string-field "archive format" format)) (list)
      (list (seed-input "unpacker" unpacker) (seed-input "source" source))
      (list (ordinary-output "out")))))
(define (runtime-mount destination input path)
  (list "runtime-mount" (string-field "mount destination" destination)
        (string-field "mount input" input) (string-field "mount path" path)))
(define (derivation-with-mounts builder path args env inputs outputs mounts)
  (list "derivation-v2" (string-field "builder" builder) (string-field "builder path" path)
        (list-field "arguments" args) (list-field "environment" env)
        (list-field "inputs" inputs) (list-field "outputs" outputs) (list-field "mounts" mounts)))
;; Assemble a Rust seed sysroot using only declared compiler and std outputs.
(define (assemble-rust-sysroot name system helper compiler hoststd targetstd compiler-path host-path target-path)
  (package name system
    (derivation "helper" "self" (list (string-field "compiler path" compiler-path)
                                      (string-field "host std path" host-path)
                                      (string-field "target std path" target-path))
      (list)
      (list (seed-input "helper" helper) (package-input "compiler" compiler "out")
            (package-input "hoststd" hoststd "out") (package-input "targetstd" targetstd "out"))
      (list (ordinary-output "out")))))

;; Network access is explicit and valid only for a single fixed output.
(define (network-derivation builder path args env inputs outputs mounts)
  (list "derivation-v3" (string-field "builder" builder) (string-field "builder path" path)
        (list-field "arguments" args) (list-field "environment" env)
        (list-field "inputs" inputs) (list-field "outputs" outputs) (list-field "mounts" mounts)))
(define (input-path-components components)
  (if (null? components) ""
      (if (not (string? (car components))) (error "input-path: path components must be strings")
          (if (null? (cdr components)) (car components)
              (string-append (car components) "/" (input-path-components (cdr components)))))))
(define (input-path input . components)
  (if (and (string? input) (pair? components))
      (string-append (string-append "@input:" input) (string-append "/" (input-path-components components)))
      (error "input-path: expected an input label and literal path components")))
(define (install-files output sources destinations)
  (list "install-files" (string-field "install output" output)
        (list-field "install sources" sources) (list-field "install destinations" destinations)))
(define (configure-flag flag) (list "configure-flag" (string-field "configure flag" flag)))
(define (configure-value key value)
  (list "configure-value" (string-field "configure key" key) (string-field "configure value" value)))
(define (configure-options . options) options)
(define (working-directory path) (list "working-directory" (string-field "working directory" path)))
(define (generated-file path contents) (list "generated-file" (string-field "generated file path" path) (string-field "generated file contents" contents)))
(define (generated-file-compose path parts) (list "generated-file-compose" (string-field "generated file path" path) (list-field "generated file parts" parts)))
(define (content-literal text) (list "content-literal" (string-field "content literal" text)))
(define (input-reference input . components) (cons "input-reference" (cons (string-field "input label" input) components)))
(define (derived-environment key format paths)
  (list "derived-environment" (string-field "environment key" key) (string-field "environment format" format) (list-field "environment paths" paths)))
(define (mkdir path) (list "mkdir" (string-field "build path" path)))
(define (copy-tree input source path mode) (list "copy-tree" (string-field "input label" input) (string-field "source path" source) (string-field "build path" path) (string-field "copy mode" mode)))
(define (declared-file-copy input source path . mode) (list "declared-file-copy" (string-field "input label" input) (string-field "source path" source) (string-field "build path" path) (if (null? mode) (list) (list (string-field "copy mode" (car mode))))))
(define (symlink target path) (list "symlink" (string-field "symlink target" target) (string-field "build path" path)))
(define (applet-symlinks input path) (list "applet-symlinks" (string-field "input label" input) (string-field "tools path" path)))
(define (replace-one input path token replacement) (list "replace-one" (string-field "input label" input) (string-field "source path" path) (string-field "rewrite token" token) (string-field "rewrite replacement" replacement)))
(define (build-phase name argv env inputs outputs . extras)
  (list "build-phase" (string-field "phase name" name) (list-field "phase argv" argv)
        (list-field "phase environment" env) (list-field "phase inputs" inputs) (list-field "phase outputs" outputs)
        (if (> (length extras) 0) (if (null? (list-ref extras 0)) (list) (list (list-ref extras 0))) (list))
        (if (> (length extras) 1) (list-ref extras 1) (list))
        (if (> (length extras) 2) (list-ref extras 2) (list))
        (if (> (length extras) 3) (list-ref extras 3) (list))
        (if (> (length extras) 4) (list-ref extras 4) (list))
        (if (> (length extras) 5) (list-ref extras 5) (list))))
(define (origin-tree name hash) (list "origin-tree" (string-field "tree origin name" name) (string-field "tree origin sha256" hash)))
(define (phase-derivation builder path inputs outputs phases)
  (list "derivation-v4" (string-field "builder" builder) (string-field "builder path" path)
        (list) (list) (list-field "inputs" inputs) (list-field "outputs" outputs) (list)
        (list-field "phases" phases)))
(define (phase-derivation-with-mounts builder path inputs outputs phases mounts)
  (list "derivation-v4" (string-field "builder" builder) (string-field "builder path" path)
        (list) (list) (list-field "inputs" inputs) (list-field "outputs" outputs)
        (list-field "mounts" mounts)
        (list-field "phases" phases)))
;; Fetch one verified file with explicitly declared DNS configuration.
(define (fetch-source name system fetcher resolver url hash)
  (package name system
    (network-derivation "fetcher" "self" (list (string-field "source URL" url)) (list)
      (list (seed-input "fetcher" fetcher) (seed-input "resolver" resolver))
      (list (fixed-output "out" (string-field "source SHA-256" hash)))
      (list (runtime-mount "/etc/resolv.conf" "resolver" "self")))))

;; ---------------------------------------------------------------------------
;; IR v5 additions (frozen; see docs/ir-v5.md).
;; `import` forms are resolved by the Rust loader before evaluation; at run
;; time they are no-ops.
(define (import path) #t)
;; Splice a group of declarations (for example a library's package set) into
;; a module. Nested groups flatten; identical repeated declarations merge.
(define (declarations . items) (cons "declarations" items))
;; `(include-text name "path")` binds name to a file's text; the loader reads
;; the file and binds the value first, so at run time the form just returns it.
(define (include-text value path) value)
;; A pinned upstream seed: an origin plus where the orchestrator may fetch it.
;; urls is one string or a list; content is "source" or "binary". Only the
;; name and hash enter derivation identity.
(define (source name hash urls content)
  (list "source" (string-field "source name" name) (string-field "source sha256" hash)
        (if (string? urls) (list urls) (list-field "source urls" urls))
        (string-field "source content" content)))
;; A tree seed from a Git commit (Phase 14): `hash` is the ruix-tree-v1
;; content hash of the commit's tree, as `git archive` exports it. Use the
;; name as a seed input; the tree is a directory.
(define (git-source name hash url commit)
  (list "git-source" (string-field "source name" name) (string-field "tree sha256" hash)
        (string-field "git URL" url) (string-field "git commit" commit)))
;; Unpack an archive inside the trusted orchestrator (no unpacker seed).
(define (builtin-derivation builtin args inputs outputs)
  (list "builtin-derivation" (string-field "builtin" builtin) (list-field "arguments" args)
        (list-field "inputs" inputs) (list-field "outputs" outputs)))
(define (unpack name system source format)
  (package name system
    (builtin-derivation "unpack" (list (string-field "archive format" format))
      (list (seed-input "source" source)) (list (ordinary-output "out")))))
;; A graft (roadmap Phase 12): the output of package `original`, with every
;; reference to an `old` package's output replaced by its `new` one, built
;; by rewriting bytes instead of rebuilding. replacements is a list of
;; (old new) package names; each pair's names must be the same length, so
;; store paths keep their length, and the graft is usually named like the
;; original for the same reason.
(define (graft-inputs replacements n)
  (if (null? replacements)
      (list)
      (append (list (package-input (string-append "old-" (number->string n)) (car (car replacements)) "out")
                    (package-input (string-append "new-" (number->string n)) (car (cdr (car replacements))) "out"))
              (graft-inputs (cdr replacements) (+ n 1)))))
(define (graft name system original replacements)
  (package name system
    (builtin-derivation "graft" (list)
      (cons (package-input "original" original "out") (graft-inputs replacements 0))
      (list (ordinary-output "out")))))
