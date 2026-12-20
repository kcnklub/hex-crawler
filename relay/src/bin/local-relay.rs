//! Runs the stand-in relay: `cargo run -p hex-crawler-relay [port]`. It prints its address;
//! start the game with `HEX_CRAWLER_RELAY` set to it to host and join between windows on this
//! machine.

fn main() {
    let port = match std::env::args().nth(1) {
        Some(port) => port.parse().expect("usage: local-relay [port]"),
        None => 0,
    };
    let address = relay::local::start(port).expect("the relay opened its port");
    println!("{address}");
    loop {
        std::thread::park();
    }
}
