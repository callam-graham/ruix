//! The router example (Phase 25), lowered from scheme/systems/router.scm:
//! networking with several interfaces, forwarding and NAT in the
//! firewall, and WireGuard peers that must have a post-quantum preshared
//! key; dynamic DNS and WireGuard peers named by host name (Phase 25b).

use std::path::{Path, PathBuf};

fn scheme() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scheme")
}

fn router_source() -> String {
    std::fs::read_to_string(scheme().join("systems/router.scm")).unwrap()
}

/// Evaluate `source` as if it were a file in scheme/systems/.
fn evaluate(source: &str) -> Result<ruix_evaluator::OperatingSystem, String> {
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(scheme().join("lib"), dir.path().join("lib")).unwrap();
    std::fs::create_dir(dir.path().join("systems")).unwrap();
    let file = dir.path().join("systems/test.scm");
    std::fs::write(&file, source).unwrap();
    ruix_evaluator::evaluate_operating_system_file(&file).map_err(|e| e.to_string())
}

#[test]
fn router_lowers_networking_forwarding_and_nat() {
    let os = evaluate(&router_source()).unwrap();
    let m = &os.manifest;
    let rules = &m.static_files["/etc/nftables.conf"];
    for line in [
        "iifname \"lan\" tcp dport 22 accept",
        "udp dport 51820 accept",
        "chain forward {",
        "iifname \"lan\" accept",
        "iifname \"iot\" oifname \"wan\" accept",
        "log prefix \"ruix-firewall-forward: \"",
        "type nat hook postrouting priority srcnat; policy accept;",
        "oifname \"wan\" masquerade",
    ] {
        assert!(rules.contains(line), "{line} missing from\n{rules}");
    }
    // No port forward: no prerouting chain.
    assert!(!rules.contains("prerouting"));

    let net = &m.services["networking"];
    assert!(net.one_shot);
    assert!(net.writable.contains("/proc/sys/net"));
    assert!(net.command[0].ends_with("-ruix-base-0.1.0-out/bin/ruix-net"));
    assert_eq!(net.command[1..], ["up", "/etc/ruix/network.conf"]);
    assert_eq!(net.stop_command[1], "down");
    let conf: Vec<_> = m.static_files["/etc/ruix/network.conf"]
        .lines()
        .filter(|l| !l.starts_with('#'))
        .collect();
    assert_eq!(
        conf,
        [
            "forwarding",
            "interface wan 52:54:00:00:00:01",
            "interface lan 52:54:00:00:00:02",
            "vlan iot lan 20",
            "dhcp wan",
            "address lan 192.168.10.1/24",
            "address iot 192.168.20.1/24",
            "nameserver 127.0.0.1",
        ]
    );

    // DHCP on wan only, as its own service; name servers are declared, so
    // its lease does not replace resolv.conf.
    let dhcp = &m.services["dhcp-wan"];
    assert!(dhcp.requires.contains("networking"));
    assert!(!m.services.contains_key("dhcp-lan"));
    assert_eq!(dhcp.command[1..], ["dhcp", "wan", "--no-dns"]);

    // The phone's static preshared key is a secret of the interface's
    // service.
    let psk = "/run/secrets/wireguard/wg0/phone.psk";
    assert!(m.secrets.contains_key(psk));
    let wg = &m.services["wireguard-wg0"];
    assert!(wg.secrets.contains(psk));
    assert!(
        wg.command
            .last()
            .unwrap()
            .contains(&format!("preshared-key {psk}"))
    );
}

#[test]
fn port_forwards_add_dnat_and_a_forward_rule() {
    let source = router_source().replace(
        "(masquerade \"wan\")",
        "(masquerade \"wan\") (port-forward \"wan\" \"tcp\" 8443 \"192.168.10.5\" 443)",
    );
    let os = evaluate(&source).unwrap();
    let rules = &os.manifest.static_files["/etc/nftables.conf"];
    assert!(rules.contains("type nat hook prerouting priority dstnat; policy accept;"));
    assert!(rules.contains("iifname \"wan\" tcp dport 8443 dnat ip to 192.168.10.5:443"));
    assert!(
        rules.contains("iifname \"wan\" ip daddr 192.168.10.5 tcp dport 443 ct status dnat accept")
    );
}

#[test]
fn peers_without_a_post_quantum_key_are_refused() {
    let without = router_source().replace("(preshared-key)", "");
    let err = evaluate(&without).unwrap_err();
    assert!(
        err.contains("every peer needs a post-quantum preshared key"),
        "{err}"
    );

    // Rosenpass needs the interface's port.
    let rosenpass = router_source().replace(
        "(preshared-key)",
        "(rosenpass-peer \"a2V5\" \"192.168.10.9:9999\")",
    );
    assert!(evaluate(&rosenpass).unwrap_err().contains("rosenpass-port"));

    // Not both.
    let both = router_source().replace(
        "(preshared-key)",
        "(preshared-key) (rosenpass-peer \"a2V5\" \"192.168.10.9:9999\")",
    );
    assert!(evaluate(&both).unwrap_err().contains("not both"));
}

#[test]
fn malformed_public_keys_are_refused() {
    let bad = router_source().replace(
        "REPLACEwithTHEphonesWIREGUARDpublicKEYaaaaa=",
        "it's-not-a-key",
    );
    assert!(
        evaluate(&bad)
            .unwrap_err()
            .contains("expected a WireGuard public key")
    );
}

#[test]
fn networking_refuses_unknown_items() {
    let bad = router_source().replace("(ip-forwarding)", "(ip-forwarding) (list \"bogus\")");
    assert!(
        evaluate(&bad)
            .unwrap_err()
            .contains("networking-configuration: expected")
    );
}

#[test]
fn router_serves_dhcp_and_dns() {
    let os = evaluate(&router_source()).unwrap();
    let m = &os.manifest;
    let conf = &m.static_files["/etc/dnsmasq.conf"];
    for line in [
        "interface=lan\n",
        "interface=iot\n",
        "except-interface=lo\n",
        "server=127.0.0.1#5335\n",
        "domain=home.arpa\n",
        "local=/home.arpa/\n",
        "dhcp-range=192.168.10.100,192.168.10.200,12h\n",
        "dhcp-host=52:54:00:00:00:10,192.168.10.5,nas\n",
        "dhcp-leasefile=/var/lib/dnsmasq/leases\n",
    ] {
        assert!(conf.contains(line), "{line} missing from\n{conf}");
    }
    let dnsmasq = &m.services["dnsmasq"];
    assert_eq!(dnsmasq.user, "dnsmasq");
    assert!(dnsmasq.capabilities.contains("net_bind_service"));
    assert!(dnsmasq.writable.contains("/var/lib/dnsmasq"));
    let rules = &m.static_files["/etc/nftables.conf"];
    assert!(rules.contains("iifname \"lan\" udp dport { 67, 547 } accept"));
    assert!(rules.contains("iifname \"iot\" udp dport 53 accept"));
    assert!(rules.contains("iifname \"lan\" icmpv6 type nd-router-solicit accept"));

    let unbound = &m.static_files["/etc/unbound/unbound.conf"];
    assert!(unbound.contains("    interface: 127.0.0.1@5335\n"));
    assert!(unbound.contains("auto-trust-anchor-file: \"/var/lib/unbound/root.key\""));
    assert!(!unbound.contains("forward-zone"));
    assert!(m.static_files["/etc/unbound/root-anchor"].contains(". IN DS 20326 8 2 "));
    assert_eq!(m.services["unbound"].user, "unbound");
}

#[test]
fn unbound_can_forward_over_tls() {
    let source = router_source().replace(
        "(unbound-listen \"127.0.0.1\" \"::1\" \"127.0.0.1@5335\")",
        "(unbound-listen \"127.0.0.1\") (unbound-forward-tls \"9.9.9.9@853#dns.quad9.net\") \
         (unbound-option \"local-data: \\\"gate.test. A 192.0.2.7\\\"\")",
    );
    let os = evaluate(&source).unwrap();
    let unbound = &os.manifest.static_files["/etc/unbound/unbound.conf"];
    assert!(unbound.contains("forward-tls-upstream: yes"));
    assert!(unbound.contains("forward-addr: 9.9.9.9@853#dns.quad9.net"));
    assert!(unbound.contains("ca-certificates.crt"));
    assert!(unbound.contains("    local-data: \"gate.test. A 192.0.2.7\"\n"));
}

#[test]
fn router_keeps_its_name_with_dynamic_dns() {
    let os = evaluate(&router_source()).unwrap();
    let m = &os.manifest;
    let ddns = &m.services["dynamic-dns"];
    assert_eq!(ddns.user, "dynamic-dns");
    assert_eq!(
        ddns.command,
        [
            "/sbin/ruix",
            "ddns",
            "--provider",
            "desec",
            "--hostname",
            "vpn.example.dedyn.io",
            "--token-file",
            "/run/secrets/dynamic-dns/token",
            "--interval",
            "300",
            "--interface",
            "wan",
        ]
    );
    assert!(
        ddns.secrets
            .iter()
            .any(|s| s == "/run/secrets/dynamic-dns/token")
    );
    let unbound = &m.static_files["/etc/unbound/unbound.conf"];
    assert!(unbound.contains("    local-data: \"vpn.example.dedyn.io. A 192.168.10.1\"\n"));

    let dyn2 = router_source().replace(
        "(ddns-desec)",
        "(ddns-dyndns2 \"http://192.168.2.1:8053\" \"me\") (ddns-accept-private) (ddns-insecure-http) (ddns-interval 10)",
    );
    let os = evaluate(&dyn2).unwrap();
    let command = os.manifest.services["dynamic-dns"].command.join(" ");
    assert!(command.contains("--provider dyndns2"), "{command}");
    assert!(
        command.contains("--interval 10 --server http://192.168.2.1:8053 --username me"),
        "{command}"
    );
    assert!(
        command.ends_with("--interface wan --allow-private --allow-http"),
        "{command}"
    );

    let without = router_source().replace("(ddns-desec)", "");
    assert!(evaluate(&without).unwrap_err().contains("give a provider"));
}

fn vpn_source() -> String {
    std::fs::read_to_string(scheme().join("systems/vpn.scm")).unwrap()
}

#[test]
fn peers_named_by_host_name_are_watched() {
    let os = evaluate(&vpn_source()).unwrap();
    let m = &os.manifest;
    // The interface comes up without the named endpoint (no DNS needed).
    let up = m.services["wireguard-wg0"].command.last().unwrap();
    assert!(!up.contains("peer.example.org"), "{up}");
    assert!(up.contains("persistent-keepalive 25"), "{up}");
    let watch = &m.services["wireguard-wg0-endpoints"];
    let argv = watch.command.join(" ");
    assert!(
        argv.starts_with("/sbin/ruix wireguard watch wg0 --wg "),
        "{argv}"
    );
    assert!(argv.contains("--interval 30"), "{argv}");
    assert!(
        argv.contains("--peer REPLACEwithTHEpeersWIREGUARDpublicKEYaaaaaa= peer.example.org:51820"),
        "{argv}"
    );
    assert!(
        argv.ends_with("--rosenpass rosenpass-wg0 peer.example.org:9999"),
        "{argv}"
    );
    assert!(watch.requires.iter().any(|r| r == "wireguard-wg0"));
    assert!(watch.capabilities.contains("net_admin"));

    // Addresses need no watching.
    let fixed = vpn_source()
        .replace("peer.example.org:51820", "192.0.2.1:51820")
        .replace("peer.example.org:9999", "[2001:db8::1]:9999");
    let os = evaluate(&fixed).unwrap();
    assert!(!os.manifest.services.contains_key("wireguard-wg0-endpoints"));
    let up = os.manifest.services["wireguard-wg0"]
        .command
        .last()
        .unwrap()
        .clone();
    assert!(up.contains(" endpoint 192.0.2.1:51820"), "{up}");

    let faster = vpn_source().replace(
        "(rosenpass-port 9999)",
        "(rosenpass-port 9999) (endpoint-refresh-interval 10)",
    );
    let os = evaluate(&faster).unwrap();
    assert!(
        os.manifest.services["wireguard-wg0-endpoints"]
            .command
            .join(" ")
            .contains("--interval 10")
    );
}
