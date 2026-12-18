// SPDX-License-Identifier: AGPL-3.0-only
//! Generates the Swift bindings from the built library (no global install needed).
fn main() {
    uniffi::uniffi_bindgen_main()
}
