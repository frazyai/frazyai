// SPDX-License-Identifier: AGPL-3.0-only
//! Does nothing for a minute. The guard's tests run a copy of it that is called `llama-server`.
fn main() {
    std::thread::sleep(std::time::Duration::from_secs(60));
}
