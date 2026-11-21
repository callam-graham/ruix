# Phase 3 package recipe migration status

Steel recipes exist in `scheme/packages/` for musl 1.2.5, BusyBox 1.37.0, and
uutils/coreutils 0.12.0 echo. They evaluate as deterministic IR v4 plans. Run
`ruix check-recipes` to evaluate and validate recipes without executing
 derivations.

These are migration drafts, not replacements for the successful bootstrap
helpers. Helpers remain retained until helper-equivalence builds can be
revalidated.

## Exact remaining expression gaps

Addressed generically in IR v4: phase working directories, generated files,
derived environment values, pinned tree inputs, staging mkdir/copy-tree/symlink,
declared-binary applet enumeration, and guarded exactly-one source replacement.
The builder executes these operations in declaration order in its temporary
build tree. Tree seed import and helper-equivalence revalidation remain open.

- **musl:** applet links, source staging and writable permissions, and staging
directories can now be represented by generic operations. The helper's configure,
make, install, and output-tree behavior still needs equivalence revalidation.
- **BusyBox:** applet links, source staging, `/bin/pwd` rewrite, and staging
  directories can now be represented. Its config staging, build invocation,
  and output selection still need equivalence revalidation.
- **uutils echo:** generated Cargo configuration, derived environments, and
  working directories are expressible. Staging/output equivalence still needs
  revalidation.

Open work is helper-equivalence revalidation. Do not weaken determinism or
introduce package-specific constructors; retain the helpers until builds can
be revalidated.
