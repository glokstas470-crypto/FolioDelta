//! Same-key byte reconstruction; values are opaque bytes, never commands.
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub(super) const LIMIT: usize = 8 << 20;
const OPS: usize = 65_536;
const SEED: usize = 16;

fn num(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n as u32).to_le_bytes());
}
fn lit(out: &mut Vec<u8>, b: &[u8]) {
    if !b.is_empty() {
        out.push(1);
        num(out, b.len());
        out.extend_from_slice(b);
    }
}
fn copy(out: &mut Vec<u8>, off: usize, len: usize) {
    if len != 0 {
        out.push(0);
        num(out, off);
        num(out, len);
    }
}
fn same(a: &[u8], b: &[u8]) -> usize {
    a.iter()
        .zip(b)
        .position(|(x, y)| x != y)
        .unwrap_or(a.len().min(b.len()))
}

/// A sparse 16-byte anchor every 32 bytes bounds the old-side index. Greedy
/// maximal matches plus prefix/suffix give deterministic output; hash-table
/// iteration order is irrelevant (only exact-key lookups are used).
pub(super) fn make(old: &[u8], new: &[u8]) -> Option<Vec<u8>> {
    if old.len() > LIMIT || new.len() > LIMIT || new.len() < 80 || old.len() < 16 {
        return None;
    }
    let prefix = same(old, new);
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let end = new.len() - suffix;
    let mut out = Vec::new();
    num(&mut out, new.len());
    out.extend_from_slice(&Sha256::digest(new));
    copy(&mut out, 0, prefix);
    let (mut pos, mut literal) = (prefix, prefix);
    let mut ops = 2;
    if end - pos >= SEED {
        let mut table: HashMap<&[u8], usize> = HashMap::new();
        for at in (0..=old.len() - SEED).step_by(32) {
            table.entry(&old[at..at + SEED]).or_insert(at);
        }
        while end - pos >= SEED {
            if let Some(&at) = table.get(&new[pos..pos + SEED]) {
                let len = SEED + same(&old[at + SEED..], &new[pos + SEED..end]);
                // Pull a matching prefix out of the pending literal as well.
                let back = old[..at]
                    .iter()
                    .rev()
                    .zip(new[literal..pos].iter().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
                lit(&mut out, &new[literal..pos - back]);
                copy(&mut out, at - back, len + back);
                pos += len;
                literal = pos;
                ops += 2;
                if ops > OPS - 2 {
                    return None;
                }
            } else {
                pos += 1;
            }
        }
    }
    lit(&mut out, &new[literal..end]);
    copy(&mut out, old.len() - suffix, suffix);
    // Local screening is only a heuristic. Overall transmitted wire size is
    // decided by comparing both *finished* compressed candidates.
    (out.len() + 16 < new.len() - new.len() / 8).then_some(out)
}
pub(super) fn expand(old: &[u8], bytes: &[u8]) -> Result<Vec<u8>> {
    let mut b = bytes;
    fn take<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
        let (a, rest) = b.split_at_checked(n).context("truncated byte recipe")?;
        *b = rest;
        Ok(a)
    }
    fn u32le(b: &mut &[u8]) -> Result<usize> {
        Ok(u32::from_le_bytes(take(b, 4)?.try_into()?) as usize)
    }
    let size = u32le(&mut b)?;
    ensure!(
        old.len() <= LIMIT && size <= LIMIT && bytes.len() <= LIMIT,
        "byte recipe limit exceeded"
    );
    let expected = take(&mut b, 32)?;
    let mut out = Vec::with_capacity(size);
    let mut ops = 0;
    while !b.is_empty() {
        ops += 1;
        ensure!(ops <= OPS, "too many byte recipe operations");
        let tag = take(&mut b, 1)?[0];
        let off = if tag == 0 {
            u32le(&mut b)?
        } else {
            ensure!(tag == 1, "unknown byte recipe instruction");
            0
        };
        let n = u32le(&mut b)?;
        ensure!(n > 0 && n <= size - out.len(), "invalid byte recipe count");
        if tag == 0 {
            out.extend_from_slice(
                old.get(off..off.checked_add(n).context("copy range overflow")?)
                    .context("copy exceeds previous article")?,
            );
        } else {
            out.extend_from_slice(take(&mut b, n)?);
        }
    }
    ensure!(
        out.len() == size && Sha256::digest(&out).as_slice() == expected,
        "reconstructed article length or SHA-256 mismatch"
    );
    Ok(out)
}
