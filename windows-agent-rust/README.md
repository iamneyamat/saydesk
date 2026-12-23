# SayDesk PC app

The Windows app, in Rust. `crates/agent-core` does the work: commands,
safety checks, connections, and the brain loop. `crates/agent-app` is
the window, the notch, the AI services, and live voice.

```
cargo test --workspace
cargo build --release -p agent-app
```

The app is then at `target/release/saydesk.exe`. To make the installer,
install [Inno Setup 6](https://jrsoftware.org/isinfo.php) and compile
`installer/SayDesk.iss`.

To build with your own relay address already filled in, set
`SAYDESK_DEFAULT_RELAY` to it before `cargo build`. Do not share that
build; the address is inside the file.
