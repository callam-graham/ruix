//! ruix's networking (Phase 28): interfaces, addresses, routes and DHCP
//! leases over netlink, in place of BusyBox's `ip` and `udhcpc`.
//! `scheme/lib/services/base.scm` runs it as sandboxed services.

pub mod client;
pub mod config;
pub mod dhcp;
pub mod netlink;
pub mod setup;
