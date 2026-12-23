// SPDX-License-Identifier: AGPL-3.0-only
//! Where the app's other programs are: `frazy-hub`, and `engine/` beside it (`app/stage.sh` puts them together).
use std::path::{Path, PathBuf};

/// The hub inside the app. On macOS `Contents/Helpers`, where signing expects programs; elsewhere the app's resources.
pub fn hub(program: &Path, resources: Option<&Path>) -> Result<PathBuf, String> {
    let name = format!("frazy-hub{}", std::env::consts::EXE_SUFFIX);
    let mut places = Vec::new();
    if let Some(contents) = program.parent().and_then(Path::parent) {
        places.push(contents.join("Helpers"));
    }
    if let Some(resources) = resources {
        places.push(resources.join("helpers"));
    }
    if cfg!(debug_assertions) {
        // `npx tauri dev` runs without a bundle.
        places.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../stage/helpers"));
    }
    places
        .into_iter()
        .map(|p| p.join(&name))
        .find(|p| p.is_file())
        .ok_or_else(|| "a part of Frazy is missing (its hub): install Frazy again".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_hub_in_a_mac_bundle_and_among_resources() {
        let name = format!("frazy-hub{}", std::env::consts::EXE_SUFFIX);
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("Frazy.app/Contents/MacOS/frazy");
        let resources = dir.path().join("resources");
        for folder in [
            resources.join("helpers"),
            dir.path().join("Frazy.app/Contents/Helpers"),
        ] {
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(&name), b"").unwrap();
            assert_eq!(hub(&program, Some(&resources)), Ok(folder.join(&name)));
        }
    }
}
