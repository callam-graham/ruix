//! The desktop and build-host examples (Phase 25): kernel modules and
//! firmware, module locking, UEFI boot, the daemon and the substitute
//! server, lowered from scheme/systems/desktop.scm and builder.scm.

use std::path::Path;

fn system(name: &str) -> ruix_evaluator::OperatingSystem {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scheme/systems")
        .join(name);
    ruix_evaluator::evaluate_operating_system_file(&path).unwrap()
}

#[test]
fn desktop_loads_modules_with_firmware() {
    let os = system("desktop.scm");
    let m = &os.manifest;
    assert!(m.provenance["kernel"].ends_with("-linux-6.12.121-desktop-out/bzImage"));
    assert!(m.provenance["grub-efi"].ends_with("-grub-efi-2.14-out/share/grub/BOOTX64.EFI"));
    let links: Vec<_> = m
        .activation
        .iter()
        .filter_map(|a| match a {
            ruix_common::ActivationAction::Link { source, target } => Some((source, target)),
            _ => None,
        })
        .collect();
    assert!(links.iter().any(
        |(s, t)| *t == "/lib/modules" && s.ends_with("-linux-6.12.121-desktop-out/lib/modules")
    ));
    assert!(
        links
            .iter()
            .any(|(s, t)| *t == "/sbin/modprobe" && s.ends_with("-busybox-1.38.0-out/bin/busybox"))
    );
    let firmware = m
        .activation
        .iter()
        .find_map(|a| match a {
            ruix_common::ActivationAction::Exec { name, argv, .. } if name == "kernel-firmware" => {
                Some(argv.last().unwrap().clone())
            }
            _ => None,
        })
        .unwrap();
    assert!(firmware.contains("-linux-firmware-desktop-20261124-out/lib/firmware"));
    assert!(firmware.ends_with("> /sys/module/firmware_class/parameters/path"));
    let modules = &m.services["kernel-modules"];
    assert_eq!(modules.user, "root");
    // (device-group "snd" "audio"): changing device files' group and mode.
    assert_eq!(
        modules.capabilities.iter().collect::<Vec<_>>(),
        vec!["chown", "fowner", "sys_module"]
    );
    // On a read-only mount a device file's group and mode cannot change.
    assert!(modules.writable.contains("/dev"));
    let script = modules.command.last().unwrap();
    assert!(script.contains("-name modalias"));
    assert!(script.contains("find /dev/snd -type c"));
    assert!(script.ends_with("uevent /etc/ruix/hotplug"));
    let hotplug = &m.static_files["/etc/ruix/hotplug"];
    assert!(hotplug.contains("modprobe -q \"$MODALIAS\""));
    assert!(hotplug.contains("add:snd/*)"));
    assert!(hotplug.contains("chgrp audio \"/dev/$DEVNAME\""));
}

#[test]
fn builder_runs_the_daemon_and_serves_substitutes() {
    let os = system("builder.scm");
    let m = &os.manifest;
    let daemon = &m.services["ruix-daemon"];
    assert!(!daemon.isolated);
    assert_eq!(
        &daemon.command[..4],
        ["/sbin/ruix", "daemon", "--store", "/ruix"]
    );
    assert!(daemon.command.iter().any(|a| a == "/etc/ruix/substitutes"));
    let substitutes = &m.static_files["/etc/ruix/substitutes"];
    assert!(substitutes.starts_with("# Written by"));
    assert!(substitutes.contains("[substitutes]\nurl = https://github.com/"));
    assert!(substitutes.contains("trusted-key = replace-with-keys/substitutes.pub\n"));
    assert!(m.accounts.contains_key("ruix-daemon"));

    let publish = &m.services["substitute-publish"];
    assert_eq!(publish.user, "ruix-substitutes");
    assert!(
        publish
            .secrets
            .contains("/run/secrets/ruix-substitutes/secret-key")
    );
    assert!(publish.writable.contains("/var/lib/ruix-substitutes"));
    assert!(
        publish
            .command
            .last()
            .unwrap()
            .contains("/sbin/ruix publish --all ")
    );
    let http = &m.services["substitute-http"];
    assert_eq!(
        http.command,
        [
            "/sbin/ruix",
            "serve",
            "/var/lib/ruix-substitutes",
            "--listen",
            "0.0.0.0:8080"
        ]
    );
    assert!(m.static_files["/etc/nftables.conf"].contains("tcp dport 8080 accept"));

    // Module loading is locked after activation.
    assert!(m.activation.iter().any(|a| matches!(a,
        ruix_common::ActivationAction::Exec { name, argv, .. }
            if name == "kernel-module-lock" && argv.last().unwrap().contains("modules_disabled"))));
}

#[test]
fn desktop_runs_dbus_pipewire_and_privileged_passwd() {
    let os = system("desktop.scm");
    let m = &os.manifest;
    let dbus = &m.services["dbus"];
    assert!(dbus.command[0].ends_with("-dbus-1.16.6-out/bin/dbus-daemon"));
    assert!(
        dbus.command
            .contains(&"--config-file=/etc/dbus-1/system.conf".to_string())
    );
    // --system would name D-Bus's own configuration as well.
    assert!(!dbus.command.contains(&"--system".to_string()));
    assert!(
        m.static_files["/etc/dbus-1/system.conf"].contains("/share/dbus-1/system.conf</include>")
    );
    let execs: Vec<_> = m
        .activation
        .iter()
        .filter_map(|a| match a {
            ruix_common::ActivationAction::Exec { name, argv, .. } => Some((name, argv)),
            _ => None,
        })
        .collect();
    let (_, machine_id) = execs.iter().find(|(n, _)| *n == "dbus-machine-id").unwrap();
    assert_eq!(machine_id[1], "--ensure=/var/lib/dbus/machine-id");
    // passwd: copied set-user-ID root, under a temporary name first.
    let (_, passwd) = execs
        .iter()
        .find(|(n, _)| *n == "privileged-passwd")
        .unwrap();
    let script = passwd.last().unwrap();
    assert!(
        script.contains("-busybox-1.38.0-passwd-out/bin/passwd /run/privileged/bin/.passwd.new")
    );
    assert!(script.contains("chmod 4755 /run/privileged/bin/.passwd.new"));
    assert!(script.ends_with("/run/privileged/bin/passwd"));
    let session = &m.static_files["/etc/greetd/session"];
    assert!(
        session.contains("export PATH=\"/run/privileged/bin:/ruix/current/profile/bin:$PATH\"")
    );
    assert!(session.contains("-dbus-1.16.6-out/bin/dbus-daemon -- \"$0\""));
    assert!(session.contains("-pipewire-1.6.12-out/bin/pipewire -c pipewire-pulse.conf"));
    assert!(session.contains("-wireplumber-0.5.21-out/bin/wireplumber"));
    assert!(session.contains("export XCURSOR_THEME=\"${XCURSOR_THEME:-Adwaita}\""));
}
