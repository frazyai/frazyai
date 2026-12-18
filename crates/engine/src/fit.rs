// SPDX-License-Identifier: AGPL-3.0-only
//! Memory-fit check: before loading a model, say whether it fits on this Mac.
//!
//! Device memory = weights (the file, memory-mapped and handed to Metal)
//!               + KV cache (layers × context × (K+V width) × 2 bytes, f16)
//!               + compute buffer (calibrated on llama.cpp b13368 with one slot, ubatch 512:
//!                 ubatch × n_embd × 64 bytes + context × ubatch × 2 bytes for the attention mask)
//!               + 64 MiB for the server process itself.
//! The limit is Metal's recommendedMaxWorkingSetSize, the same number llama.cpp plans against,
//! and the 1 GiB margin is llama.cpp's own default `--fit-target`.
use crate::{gguf, metal};
use std::io;
use std::path::Path;

pub const MIB: f64 = 1024.0 * 1024.0;
const UBATCH: u64 = 512;
const MARGIN: u64 = 1024 * 1024 * 1024;
/// The server's own memory outside the model, KV and compute buffers (measured: ~60–70 MiB).
const OVERHEAD: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Fits,
    /// Under the limit but inside the 1 GiB margin: loads, but other apps may push it into swap.
    Tight,
    DoesNotFit,
}

#[derive(Debug, Clone)]
pub struct Estimate {
    pub arch: String,
    pub ctx: u64,
    pub ctx_train: Option<u64>,
    pub weights: u64,
    pub kv: u64,
    pub compute: u64,
    pub total: u64,
    pub limit: u64,
    pub ram: u64,
    pub available_now: Option<u64>,
    /// The largest context that still "fits" (keeps the margin), capped at the trained context.
    pub max_ctx_fits: u64,
    pub verdict: Verdict,
    pub notes: Vec<String>,
}

pub struct Shape {
    pub arch: String,
    pub n_layer: u64,
    pub n_embd: u64,
    /// Sum over layers of n_head_kv × (key_length + value_length).
    pub kv_width_sum: u64,
    pub ctx_train: Option<u64>,
    pub notes: Vec<String>,
}

pub fn shape(model: &Path) -> io::Result<Shape> {
    let h = gguf::read_header(model)?;
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let arch = h
        .str("general.architecture")
        .ok_or_else(|| bad("no general.architecture"))?
        .to_string();
    let k = |s: &str| format!("{arch}.{s}");
    let n_layer = h
        .int(&k("block_count"))
        .ok_or_else(|| bad("no block_count"))? as u64;
    let n_embd = h
        .int(&k("embedding_length"))
        .ok_or_else(|| bad("no embedding_length"))? as u64;
    let n_head = h.int(&k("attention.head_count")).unwrap_or(1).max(1) as u64;
    let key_len = h
        .int(&k("attention.key_length"))
        .map(|v| v as u64)
        .unwrap_or(n_embd / n_head);
    let val_len = h
        .int(&k("attention.value_length"))
        .map(|v| v as u64)
        .unwrap_or(n_embd / n_head);
    let heads_kv: Vec<u64> = match h.kv.get(&k("attention.head_count_kv")) {
        Some(gguf::Val::Int(i)) => vec![*i as u64; n_layer as usize],
        Some(gguf::Val::IntArray(a)) => a.iter().map(|&x| x as u64).collect(),
        _ => vec![n_head; n_layer as usize],
    };
    let kv_width_sum = heads_kv.iter().map(|hk| hk * (key_len + val_len)).sum();
    let mut notes = vec![];
    if h.kv.contains_key(&k("attention.sliding_window")) {
        notes.push("sliding-window attention: real KV cache is smaller than estimated (estimate errs high)".into());
    }
    if heads_kv.contains(&0) {
        notes.push(
            "some layers have no KV cache (hybrid/recurrent model): recurrent state is not counted"
                .into(),
        );
    }
    let ctx_train = h.int(&k("context_length")).map(|v| v as u64);
    Ok(Shape {
        arch,
        n_layer,
        n_embd,
        kv_width_sum,
        ctx_train,
        notes,
    })
}

pub fn kv_bytes(s: &Shape, ctx: u64) -> u64 {
    s.kv_width_sum * ctx * 2
}

pub fn compute_bytes(s: &Shape, ctx: u64) -> u64 {
    UBATCH * s.n_embd * 64 + ctx * UBATCH * 2
}

pub fn estimate(model: &Path, ctx: u64) -> io::Result<Estimate> {
    let s = shape(model)?;
    let weights = std::fs::metadata(model)?.len();
    let ram = metal::total_ram();
    let limit = metal::recommended_max_working_set().unwrap_or(ram * 2 / 3);
    let kv = kv_bytes(&s, ctx);
    let compute = compute_bytes(&s, ctx);
    let total = weights + kv + compute + OVERHEAD;
    let verdict = if total + MARGIN <= limit {
        Verdict::Fits
    } else if total <= limit {
        Verdict::Tight
    } else {
        Verdict::DoesNotFit
    };
    // Largest ctx with weights + kv(ctx) + compute(ctx) + margin <= limit.
    let per_tok = s.kv_width_sum * 2 + UBATCH * 2;
    let fixed = weights + UBATCH * s.n_embd * 64 + OVERHEAD + MARGIN;
    let mut max_ctx_fits = if limit > fixed {
        (limit - fixed) / per_tok
    } else {
        0
    };
    if let Some(t) = s.ctx_train {
        max_ctx_fits = max_ctx_fits.min(t);
    }
    let mut notes = s.notes.clone();
    if let Some(t) = s.ctx_train {
        if ctx > t {
            notes.push(format!(
                "context {ctx} is above what the model was trained for ({t})"
            ));
        }
    }
    let available_now = metal::available_ram();
    if let Some(a) = available_now {
        if total > a && verdict != Verdict::DoesNotFit {
            notes.push(format!(
                "needs {:.0} MiB but only about {:.0} MiB is free right now: other apps would be pushed into swap",
                total as f64 / MIB,
                a as f64 / MIB
            ));
        }
    }
    Ok(Estimate {
        arch: s.arch,
        ctx,
        ctx_train: s.ctx_train,
        weights,
        kv,
        compute,
        total,
        limit,
        ram,
        available_now,
        max_ctx_fits,
        verdict,
        notes,
    })
}
