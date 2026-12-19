// SPDX-License-Identifier: AGPL-3.0-only
//! frazy-engine-guard --parent PID --pidfile PATH -- /path/to/llama-server ARGS...
//!
//! Sits between the hub and `llama-server`, so that the server never outlives the hub. All of it is in
//! `frazy_platform::guard`; Windows does this itself and needs no such program.
fn main() -> std::process::ExitCode {
    frazy_platform::guard::main()
}
