pub mod dns;
pub mod loader;

pub use dns::{parse_dns_response, DnsError, DnsParsed};
pub use loader::{
    classify_interface, discover_interfaces, is_forbidden_interface, AttachedIface, DnsSample,
    EbpfConfig, EbpfRuntime, EbpfStatsSnapshot, IfaceMode, IpByteCounter,
};
