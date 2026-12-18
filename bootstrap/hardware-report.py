#!/usr/bin/env python3
"""Hardware support report (roadmap Phase 23).

Two steps, so the first can run on any machine without ruix:

  python3 hardware-report.py collect > machine.json
      Run on the machine to check (no root needed, nothing beyond Python's
      standard library). Reads /sys and /proc: the CPU, PCI and USB devices
      and the drivers bound to them, network and block devices, and the
      loaded kernel modules.

  python3 hardware-report.py compare machine.json --config <ruix kernel config> \\
      --source <unpacked Linux source> [--modules yes]
      Run in the ruix repository: maps every driver in use to the kernel
      option that builds it (from the source's Makefiles) and reports
      whether ruix's kernel has it built in (=y). The server kernel installs
      no loadable modules, so =m counts as missing; with --modules yes (the
      desktop kernel, which installs its modules) =m counts as present.

Inside a container (LXC), collect sees the host's devices and modules.
The reports describe a particular machine: keep them out of the
repository.
"""

import json
import os
import re
import sys


def read(path, default=""):
    try:
        with open(path) as f:
            return f.read().strip()
    except OSError:
        return default


def link_name(path):
    try:
        return os.path.basename(os.readlink(path))
    except OSError:
        return ""


def collect():
    cpu = {}
    for line in read("/proc/cpuinfo").splitlines():
        key, _, value = line.partition(":")
        key = key.strip()
        if key in ("model name", "vendor_id", "flags") and key not in cpu:
            cpu[key] = value.strip()
    flags = set(cpu.get("flags", "").split())
    interesting = ["vmx", "svm", "aes", "avx2", "avx512f", "sha_ni", "rdrand", "x86_64"]
    pci = []
    base = "/sys/bus/pci/devices"
    for dev in sorted(os.listdir(base)) if os.path.isdir(base) else []:
        d = os.path.join(base, dev)
        pci.append({
            "slot": dev,
            "vendor": read(f"{d}/vendor"),
            "device": read(f"{d}/device"),
            "class": read(f"{d}/class"),
            "driver": link_name(f"{d}/driver"),
            "module": link_name(f"{d}/driver/module"),
        })
    usb = []
    base = "/sys/bus/usb/devices"
    for dev in sorted(os.listdir(base)) if os.path.isdir(base) else []:
        d = os.path.join(base, dev)
        if os.path.exists(f"{d}/idVendor"):
            usb.append({
                "id": f"{read(f'{d}/idVendor')}:{read(f'{d}/idProduct')}",
                "product": read(f"{d}/product"),
                "drivers": sorted({link_name(f"{d}/{i}/driver") for i in os.listdir(d)
                                   if os.path.exists(f"{d}/{i}/driver")} - {""}),
            })
    net = []
    for iface in sorted(os.listdir("/sys/class/net")) if os.path.isdir("/sys/class/net") else []:
        driver = link_name(f"/sys/class/net/{iface}/device/driver")
        if driver:
            net.append({"interface": iface, "driver": driver})
    block = []
    for dev in sorted(os.listdir("/sys/block")) if os.path.isdir("/sys/block") else []:
        if dev.startswith(("loop", "ram", "zram", "dm-")):
            continue
        block.append({
            "device": dev,
            "driver": link_name(f"/sys/block/{dev}/device/driver")
                      or link_name(f"/sys/block/{dev}/device/device/driver"),
            "size_gib": round(int(read(f"/sys/block/{dev}/size", "0") or 0) * 512 / 2**30, 1),
        })
    modules = sorted(line.split()[0] for line in read("/proc/modules").splitlines() if line)
    # How the machine booted: UEFI exposes /sys/firmware/efi (64 or 32-bit
    # firmware), and the SecureBoot variable's last byte is 1 when enabled.
    if os.path.isdir("/sys/firmware/efi"):
        secure = ""
        for name in os.listdir("/sys/firmware/efi/efivars") if os.path.isdir("/sys/firmware/efi/efivars") else []:
            if name.startswith("SecureBoot-"):
                try:
                    with open(f"/sys/firmware/efi/efivars/{name}", "rb") as f:
                        secure = "on" if f.read()[-1:] == b"\x01" else "off"
                except OSError:
                    pass
        firmware = {"type": "uefi", "bits": read("/sys/firmware/efi/fw_platform_size"),
                    "secure_boot": secure}
    else:
        firmware = {"type": "bios"}
    return {
        "hostname": read("/proc/sys/kernel/hostname"),
        "kernel": read("/proc/sys/kernel/osrelease"),
        "container": read("/run/systemd/container") or (
            "lxc" if "container=lxc" in read("/proc/1/environ").replace("\0", "\n") else ""),
        "cpu": {"model": cpu.get("model name", ""), "vendor": cpu.get("vendor_id", ""),
                "flags": sorted(flags & set(interesting))},
        "firmware": firmware,
        "pci": pci, "usb": usb, "net": net, "block": block, "modules": modules,
    }


OBJ = re.compile(r"obj-\$\((CONFIG_[A-Z0-9_]+)\)\s*[+:]?=\s*(.*)")


def driver_options(source):
    """Module name (with _ for -) to the CONFIG options building it."""
    options = {}
    for root, _, files in os.walk(source):
        for name in files:
            if name not in ("Makefile", "Kbuild"):
                continue
            text = read(os.path.join(root, name)).replace("\\\n", " ")
            for line in text.splitlines():
                m = OBJ.search(line)
                if not m:
                    continue
                for obj in m.group(2).split():
                    if obj.endswith(".o"):
                        module = obj[:-2].replace("-", "_")
                        options.setdefault(module, set()).add(m.group(1))
    return options


def load_config(path):
    values = {}
    for line in read(path).splitlines():
        if line.startswith("CONFIG_") and "=" in line:
            key, _, value = line.partition("=")
            values[key] = value
        elif line.startswith("# CONFIG_") and line.endswith(" is not set"):
            values[line[2:-len(" is not set")]] = "n"
    return values


def compare(machine, config_path, source, modules=False):
    config = load_config(config_path)
    options = driver_options(source)
    names = {}
    for d in machine["pci"]:
        for key in ("module", "driver"):
            if d[key]:
                names.setdefault(d[key], []).append(f"PCI {d['slot']} {d['vendor']}:{d['device']} class {d['class']}")
                break
    for d in machine["usb"]:
        for drv in d["drivers"]:
            names.setdefault(drv, []).append(f"USB {d['id']} {d['product']}")
    for d in machine["net"]:
        names.setdefault(d["driver"], []).append(f"network {d['interface']}")
    for d in machine["block"]:
        if d["driver"]:
            names.setdefault(d["driver"], []).append(f"disk {d['device']} ({d['size_gib']} GiB)")
    rows = []
    # Kernel core drivers (not modules), whatever an unrelated Makefile
    # line of the same name says.
    core = {"usb", "hub", "sd", "pcieport", "usbfs"}
    for name, uses in sorted(names.items()):
        opts = [] if name in core else sorted(options.get(name.replace("-", "_"), []))
        states = {o: config.get(o, "n") for o in opts}
        if not opts:
            status = "unknown (core or not a module)"
        elif any(v == "y" for v in states.values()):
            status = "built in"
        elif modules and any(v == "m" for v in states.values()):
            status = "module"
        elif any(v == "m" for v in states.values()):
            status = "MISSING (module only; ruix installs no modules)"
        else:
            status = "MISSING"
        rows.append({"driver": name, "options": states, "status": status, "used_by": uses})
    # Loaded modules no device lists (file systems, netfilter, virtualisation...).
    listed = {r["driver"].replace("-", "_") for r in rows}
    extra = []
    for module in machine["modules"]:
        if module.replace("-", "_") in listed:
            continue
        opts = sorted(options.get(module.replace("-", "_"), []))
        states = {o: config.get(o, "n") for o in opts}
        present = ("y", "m") if modules else ("y",)
        if opts and not any(v in present for v in states.values()):
            extra.append({"module": module, "options": states})
    return rows, extra


def markdown(machine, rows, extra):
    out = [f"# Hardware report: {machine['hostname']}", ""]
    note = f" (in a {machine['container']} container: the host's devices)" if machine["container"] else ""
    out.append(f"Kernel {machine['kernel']}{note}. CPU: {machine['cpu']['model']} "
               f"({', '.join(machine['cpu']['flags'])}).")
    fw = machine.get("firmware")
    if fw is None:
        out.append("Firmware: not recorded (collected before reports included it).")
    elif fw["type"] == "uefi":
        out.append(f"Firmware: UEFI ({fw.get('bits') or '?'}-bit"
                   + (f", Secure Boot {fw['secure_boot']}" if fw.get("secure_boot") else "") + ").")
    else:
        out.append("Firmware: BIOS (or UEFI with legacy boot).")
    out += ["", "## Drivers in use", "", "| Driver | Status | Kernel options (ruix) | Used by |",
            "|---|---|---|---|"]
    for r in rows:
        opts = ", ".join(f"{k}={v}" for k, v in r["options"].items()) or "-"
        out.append(f"| {r['driver']} | {r['status']} | {opts} | {'; '.join(r['used_by'])} |")
    missing = [r for r in rows if r["status"].startswith("MISSING")]
    out += ["", f"{len(missing)} of {len(rows)} drivers in use are missing from ruix's kernel.", "",
            "## Other loaded modules ruix's kernel lacks", "",
            "Features the running system uses without a device (file systems, netfilter, "
            "virtualisation, ...); not all are needed.", ""]
    for e in extra:
        opts = ", ".join(f"{k}={v}" for k, v in e["options"].items())
        out.append(f"- `{e['module']}`: {opts}")
    return "\n".join(out) + "\n"


def main():
    args = sys.argv[1:]
    if args[:1] == ["collect"]:
        json.dump(collect(), sys.stdout, indent=1)
        print()
        return
    if args[:1] == ["compare"] and len(args) >= 2:
        opts = dict(zip(args[2::2], args[3::2]))
        machine = json.load(open(args[1]))
        rows, extra = compare(machine, opts["--config"], opts["--source"],
                              opts.get("--modules") == "yes")
        print(markdown(machine, rows, extra))
        return
    sys.exit(__doc__)


if __name__ == "__main__":
    main()
