// SPDX-License-Identifier: AGPL-3.0-only
//! Reads the key/value header of a GGUF model file (not the tensors) — enough for the fit check.
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

#[derive(Debug, Clone)]
pub enum Val {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    /// Integer arrays are kept (some models give per-layer head counts).
    IntArray(Vec<i64>),
    /// Other arrays only keep their length (e.g. the tokenizer's token list gives the vocabulary size).
    Array(u64),
}

pub struct Header {
    pub version: u32,
    pub tensor_count: u64,
    pub kv: HashMap<String, Val>,
}

impl Header {
    pub fn int(&self, k: &str) -> Option<i64> {
        match self.kv.get(k)? {
            Val::Int(i) => Some(*i),
            _ => None,
        }
    }
    pub fn str(&self, k: &str) -> Option<&str> {
        match self.kv.get(k)? {
            Val::Str(s) => Some(s),
            _ => None,
        }
    }
}

pub fn read_header(path: &Path) -> io::Result<Header> {
    let mut r = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic)?;
    if &magic != b"GGUF" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a GGUF file",
        ));
    }
    let version = u32_(&mut r)?;
    if version < 2 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("GGUF v{version} is too old"),
        ));
    }
    let tensor_count = u64_(&mut r)?;
    let kv_count = u64_(&mut r)?;
    let mut kv = HashMap::new();
    for _ in 0..kv_count {
        let key = string(&mut r)?;
        let ty = u32_(&mut r)?;
        kv.insert(key, value(&mut r, ty)?);
    }
    Ok(Header {
        version,
        tensor_count,
        kv,
    })
}

fn value<R: Read>(r: &mut R, ty: u32) -> io::Result<Val> {
    Ok(match ty {
        0 => Val::Int(n::<1, _>(r)?[0] as i64),
        1 => Val::Int(n::<1, _>(r)?[0] as i8 as i64),
        2 => Val::Int(u16::from_le_bytes(n(r)?) as i64),
        3 => Val::Int(i16::from_le_bytes(n(r)?) as i64),
        4 => Val::Int(u32_(r)? as i64),
        5 => Val::Int(i32::from_le_bytes(n(r)?) as i64),
        6 => Val::Float(f32::from_le_bytes(n(r)?) as f64),
        7 => Val::Bool(n::<1, _>(r)?[0] != 0),
        8 => Val::Str(string(r)?),
        9 => {
            let ety = u32_(r)?;
            let len = u64_(r)?;
            if matches!(ety, 0..=5 | 10 | 11) {
                let mut v = Vec::with_capacity(len.min(4096) as usize);
                for _ in 0..len {
                    if let Val::Int(i) = value(r, ety)? {
                        v.push(i);
                    }
                }
                Val::IntArray(v)
            } else {
                for _ in 0..len {
                    value(r, ety)?;
                }
                Val::Array(len)
            }
        }
        10 => Val::Int(u64_(r)? as i64),
        11 => Val::Int(i64::from_le_bytes(n(r)?)),
        12 => Val::Float(f64::from_le_bytes(n(r)?)),
        t => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("unknown GGUF type {t}"),
            ))
        }
    })
}

fn n<const N: usize, R: Read>(r: &mut R) -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn u32_<R: Read>(r: &mut R) -> io::Result<u32> {
    Ok(u32::from_le_bytes(n(r)?))
}
fn u64_<R: Read>(r: &mut R) -> io::Result<u64> {
    Ok(u64::from_le_bytes(n(r)?))
}
fn string<R: Read>(r: &mut R) -> io::Result<String> {
    let len = u64_(r)?;
    if len > 1 << 24 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "string too long",
        ));
    }
    let mut b = vec![0u8; len as usize];
    r.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}
