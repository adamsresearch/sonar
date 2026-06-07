#![allow(dead_code)]

mod core;
mod db;
mod error;
mod transport;
mod upstream;

#[cfg(test)]
mod testutil;
#[cfg(test)]
mod integration_tests;

struct UserServer {
}

impl UserServer {
    // HTTP routes for user-facing functionality
}

struct UpstreamServer {
}

impl UpstreamServer {
    // HTTP routes for upstream servicing
}

fn main() {
    println!("Hello, world!");
}
