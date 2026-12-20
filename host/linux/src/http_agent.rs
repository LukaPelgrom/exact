use std::time::Duration;
#[cfg(feature = "http-tls")]
use ureq::tls::{RootCerts, TlsConfig};

pub(crate) fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(Duration::from_secs(15)))
        .proxy(None);
    #[cfg(feature = "http-tls")]
    let config = config.tls_config(
        TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .build(),
    );
    config.build().into()
}
