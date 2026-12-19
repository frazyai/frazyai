// SPDX-License-Identifier: AGPL-3.0-only
//! Shared by the tests that start an engine the way the app does.
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

/// An engine folder with a stand-in `llama-server` (`examples/fake-llama-server.rs`) and guard, and a model file.
pub fn stand_in_engine(dir: &Path) -> (PathBuf, PathBuf) {
    let engine_dir = dir.join("engine");
    std::fs::create_dir(&engine_dir).unwrap();
    // Cargo puts examples in a folder next to the programs.
    let fake =
        Path::new(env!("CARGO_BIN_EXE_frazy-hub")).with_file_name("examples/fake-llama-server");
    assert!(fake.is_file(), "cargo test builds {}", fake.display());
    symlink(fake, engine_dir.join("llama-server")).unwrap();
    // The real guard's command line: --parent PID --pidfile FILE -- SERVER ARGS
    let guard = engine_dir.join("frazy-engine-guard");
    std::fs::write(
        &guard,
        "#!/bin/sh\necho $$ > \"$4\"\nshift 5\nexec \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&guard, std::fs::Permissions::from_mode(0o755)).unwrap();
    let model = dir.join("stand-in.gguf");
    std::fs::write(&model, b"").unwrap();
    (engine_dir, model)
}
