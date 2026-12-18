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
    assert_eq!(
        modules.capabilities.iter().collect::<Vec<_>>(),
        vec!["sys_module"]
    );
    let script = modules.command.last().unwrap();
    assert!(script.contains("-name modalias"));
    assert!(script.ends_with("uevent /etc/ruix/hotplug"));
    assert!(m.static_files["/etc/ruix/hotplug"].contains("modprobe -q \"$MODALIAS\""));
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
