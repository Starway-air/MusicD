use std::sync::OnceLock;
use std::time::Duration;

pub(crate) fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(8)
            .connect_timeout(Duration::from_secs(15))
            .user_agent("MusicDesk/1.0")
            .build()
            .expect("shared HTTP client")
    })
}

/// Shared transport for manifests and executable payloads. Refuse insecure
/// redirect hops before sending the next request, even if the final URL is TLS.
pub(crate) fn https_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .https_only(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(8)
            .connect_timeout(Duration::from_secs(15))
            .user_agent(concat!("MusicDesk/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                let url = attempt.url();
                if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some()
                {
                    attempt.error("重定向地址必须使用不含凭据的 HTTPS 链接")
                } else if attempt.previous().len() >= 10 {
                    attempt.error("重定向次数过多")
                } else {
                    attempt.follow()
                }
            }))
            .build()
            .expect("shared HTTPS client")
    })
}

pub(crate) fn client_no_redirect() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(8)
            .connect_timeout(Duration::from_secs(15))
            .user_agent("MusicDesk/1.0")
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("shared no-redirect HTTP client")
    })
}

pub(crate) fn blocking_client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(8)
            .connect_timeout(Duration::from_secs(15))
            .user_agent("MusicDesk/1.0")
            .build()
            .expect("shared blocking HTTP client")
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn shared_clients_are_singletons() {
        assert!(std::ptr::eq(super::client(), super::client()));
        assert!(std::ptr::eq(
            super::client_no_redirect(),
            super::client_no_redirect()
        ));
        assert!(std::ptr::eq(
            super::blocking_client(),
            super::blocking_client()
        ));
    }
}
