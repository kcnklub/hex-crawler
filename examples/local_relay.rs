//! Runs the stand-in relay from src/local_relay.rs: `cargo run --example local_relay [port]`.
//! It prints its address; start the game with `HEX_CRAWLER_RELAY` set to it to host and join
//! between windows on this machine.

#[path = "../src/local_relay.rs"]
mod local_relay;

fn main() {
    let port = match std::env::args().nth(1) {
        Some(port) => port.parse().expect("usage: local_relay [port]"),
        None => 0,
    };
    let address = local_relay::start(port).expect("the relay opened its port");
    println!("{address}");
    loop {
        std::thread::park();
    }
}
