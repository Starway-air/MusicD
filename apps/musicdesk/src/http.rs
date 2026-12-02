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
