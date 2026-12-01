# Locked GPUI Component override

`gpui-component/` contains the library source and locale files from crates.io `gpui-component 0.3.1`, under its original Apache 2.0 license. The workspace's `.cargo/config.toml` uses Cargo's path override with the same dependency graph and lockfile.

The local input wheel handler stops propagation only when the input can scroll in the event's direction. Two highlighter imports use the primitive `usize` constants to keep the local library warning-free on current Rust.
