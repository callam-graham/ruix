"""Build and install a Python package without pip (python-package, Phase 21).

Like Guix's python-build-system, this calls the package's PEP 517 build
backend directly and unpacks the wheel itself, so the build frontends
(pypa/build, installer, pip) need not be bootstrapped first.

  ruix-pep517.py build <wheel-dir>
      Builds a wheel of the package in the current directory with the
      backend its pyproject.toml names (setuptools' legacy backend when it
      names none), honouring backend-path.
  ruix-pep517.py install <wheel> <prefix> <deps-file>
      Unpacks the wheel into <prefix>/lib/pythonX.Y/site-packages, writes
      its console scripts to <prefix>/bin, records the site-packages
      directories of its run-time dependencies (one per line in
      <deps-file>) in ruix-<name>.pth, and byte-compiles it reproducibly.
"""

import compileall
import configparser
import importlib
import os
import sys
import tomllib
import zipfile


def build(out):
    system = {}
    if os.path.exists("pyproject.toml"):
        with open("pyproject.toml", "rb") as f:
            system = tomllib.load(f).get("build-system", {})
    backend = system.get("build-backend", "setuptools.build_meta:__legacy__")
    for path in reversed(system.get("backend-path", [])):
        sys.path.insert(0, os.path.abspath(path))
    module, _, attrs = backend.partition(":")
    hooks = importlib.import_module(module)
    for attr in filter(None, attrs.split(".")):
        hooks = getattr(hooks, attr)
    os.makedirs(out, exist_ok=True)
    name = hooks.build_wheel(os.path.abspath(out))
    print(f"ruix: built {name} with {backend}")


def script(python, site, module, attr):
    # The script adds its package's site-packages as a site directory, so
    # the package's ruix-*.pth puts its dependencies on the path too.
    return (
        f"#!{python}\n"
        "import site, sys\n"
        f"site.addsitedir({site!r})\n"
        f"from {module} import {attr.split('.')[0]}\n"
        f"sys.exit({attr}())\n"
    )


def install(wheel, prefix, deps_file):
    version = f"python{sys.version_info.major}.{sys.version_info.minor}"
    site = os.path.join(prefix, "lib", version, "site-packages")
    bindir = os.path.join(prefix, "bin")
    os.makedirs(site, exist_ok=True)
    python = sys.executable
    with zipfile.ZipFile(wheel) as zf:
        names = zf.namelist()
        info = next(n.split("/")[0] for n in names if n.split("/")[0].endswith(".dist-info"))
        data = info[: -len(".dist-info")] + ".data"
        for member in zf.infolist():
            if member.is_dir():
                continue
            parts = member.filename.split("/")
            if parts[0] == data:
                scheme, rest = parts[1], parts[2:]
                base = {
                    "purelib": site,
                    "platlib": site,
                    "scripts": bindir,
                    "data": prefix,
                    "headers": os.path.join(prefix, "include", version, info.split("-")[0]),
                }[scheme]
                target = os.path.join(base, *rest)
            else:
                target = os.path.join(site, *parts)
            os.makedirs(os.path.dirname(target), exist_ok=True)
            content = zf.read(member)
            if parts[0] == data and parts[1] == "scripts" and content.startswith(b"#!python"):
                content = b"#!" + python.encode() + content[len(b"#!python"):]
            with open(target, "wb") as f:
                f.write(content)
            mode = (member.external_attr >> 16) & 0o777
            if mode & 0o111 or (parts[0] == data and parts[1] == "scripts"):
                os.chmod(target, 0o755)
        entry_points = os.path.join(site, info, "entry_points.txt")
        if os.path.exists(entry_points):
            config = configparser.ConfigParser(delimiters=("=",))
            config.optionxform = str
            config.read(entry_points)
            for section in ("console_scripts", "gui_scripts"):
                if not config.has_section(section):
                    continue
                for name, ref in config.items(section):
                    module, _, attr = ref.strip().partition(":")
                    attr = attr.split("[")[0].strip()
                    os.makedirs(bindir, exist_ok=True)
                    path = os.path.join(bindir, name)
                    with open(path, "w") as f:
                        f.write(script(python, site, module.strip(), attr))
                    os.chmod(path, 0o755)
        # pip's metadata: installed by ruix, and no RECORD to uninstall
        # with (the store is immutable).
        with open(os.path.join(site, info, "INSTALLER"), "w") as f:
            f.write("ruix\n")
        record = os.path.join(site, info, "RECORD")
        if os.path.exists(record):
            os.remove(record)
    with open(deps_file) as f:
        deps = [line.strip() for line in f if line.strip()]
    if deps:
        name = info[: -len(".dist-info")].split("-")[0].lower()
        with open(os.path.join(site, f"ruix-{name}.pth"), "w") as f:
            f.write("".join(d + "\n" for d in deps))
    ok = compileall.compile_dir(
        site,
        quiet=1,
        invalidation_mode=compileall.py_compile.PycInvalidationMode.UNCHECKED_HASH,
    )
    if not ok:
        # Some packages ship files for other Python versions (test data);
        # they stay uncompiled, as with pip.
        print("ruix: some files were not byte-compiled")
    print(f"ruix: installed {info} in {site}")


if __name__ == "__main__":
    command = sys.argv[1:2]
    if command == ["build"] and len(sys.argv) == 3:
        build(sys.argv[2])
    elif command == ["install"] and len(sys.argv) == 5:
        install(*sys.argv[2:])
    else:
        sys.exit(__doc__)
