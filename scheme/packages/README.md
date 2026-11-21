`example.scm` demonstrates a two-package graph using the recorded development
test seed. See `docs/phase2.md` for evaluation and build commands.

Phase 3 recipes for musl, BusyBox, and uutils echo are present. Their current
IR v4 phase plans are deterministic and validate with `ruix check-recipes`,
but they do not yet replace the successful bootstrap helpers because specific
staging and artifact steps are not expressible in the current language. See
[`docs/phase3-package-recipes.md`](../../docs/phase3-package-recipes.md) for
the exact gaps and helper status.
