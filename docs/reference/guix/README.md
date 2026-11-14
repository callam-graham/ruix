# Guix architectural reference

[Open the English GNU Guix 1.5.0 manual](guix.html).

This is a pinned reference for ruix's architecture, not documentation of ruix's
implemented behavior. Guix compatibility is not required. Project decisions and
intentional differences belong in [the project plan](../../../plan.md).

## Provenance

- Upstream version: GNU Guix 1.5.0 (release-pinned snapshot).
- Manual URL: https://guix.gnu.org/manual/1.5.0/en/guix.html
- Retrieved: 2026-11-14 UTC.
- Original upstream HTML SHA-256:
  `5a5a01e3ab16b106e3eaccd31c9b4dc9a845e282236da9a19b84b6cb0a3cd626`.
- Images come from the same versioned manual's `images/` directory. Website
  styling assets come from https://guix.gnu.org/themes/initial/ at retrieval time;
  those theme URLs are not release-versioned. `SHA256SUMS` pins the local files.

The manual's text, copyright notices, and embedded GNU Free Documentation License
are retained. Its notice specifies GFDL version 1.3 or later, with no Invariant
Sections, Front-Cover Texts, or Back-Cover Texts. See the manual's license section
for the full terms; upstream assets retain their respective licenses.

Local presentation changes: stylesheet and image paths are relative for offline
use; remaining site-root navigation links point to the upstream website; web-font
declarations are removed from `manual.css` so installed fallback fonts are used.
No manual prose has been changed. External references still require a network.

## Relevant sections

- [Defining packages](guix.html#Defining-Packages)
- [Derivations](guix.html#Derivations)
- [The store](guix.html#The-Store)
- [G-expressions / staged build code](guix.html#G_002dExpressions)
- [Service composition](guix.html#Service-Composition)
- [Shepherd services](guix.html#Shepherd-Services)
- [System commands and generations](guix.html#Invoking-guix-system)
- [Bootstrapping](guix.html#Bootstrapping)

## Updating deliberately

Choose a specific upstream release, download its single-page English HTML and
referenced images, and refresh the theme assets. Preserve copyright and license
notices. Apply only the presentation changes listed above. Record the new version,
source URL, retrieval date, and original HTML hash here. Check local images,
stylesheets, CSS dependencies, and this index's anchors before regenerating the
checksums:

```sh
cd docs/reference/guix
find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 sha256sum > SHA256SUMS
sha256sum --check SHA256SUMS
```

Review changes before accepting a new reference snapshot; do not automatically
replace this directory with the moving upstream manual.
