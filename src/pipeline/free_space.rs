// SPDX-License-Identifier: GPL-2.0-only
//! The unused part of each memory region, as extra chunks.

use super::PipelineCtx;
use crate::Result;
use crate::model::{AddrSpace, Binary, Span};
use std::sync::Arc;

/// `span` minus the sorted, merged `taken` spans.
fn subtract(span: Span, taken: &[Span]) -> Vec<Span> {
    let mut out = Vec::new();
    let mut cursor = span.start;
    for t in taken {
        if t.end <= cursor {
            continue;
        }
        if t.start >= span.end {
            break;
        }
        if t.start > cursor {
            out.push(Span::new(cursor, t.start));
        }
        cursor = cursor.max(t.end);
    }
    if cursor < span.end {
        out.push(Span::new(cursor, span.end));
    }
    out
}

/// Add the unused parts of `bin`'s memory regions as free chunks, after
/// its other chunks, so regions add up to their size. Cached, so a rerun
/// gives the same binary.
pub fn add_free_space(ctx: &mut PipelineCtx, bin: &Arc<Binary>) -> Result<Arc<Binary>> {
    let regions = bin.memory_regions();
    // Taken: everything with an address, at runtime or load time.
    let mut taken: Vec<Span> = Vec::new();
    for c in bin.chunks.chunks() {
        taken.extend(c.span_in(AddrSpace::Vma));
        taken.extend(c.span_in(AddrSpace::Lma));
    }
    taken.sort();
    let free: Vec<Span> = regions
        .iter()
        .flat_map(|r| subtract(r.span(), &taken))
        .collect();
    ctx.note(format!(
        "{}: {} bytes free in {} regions",
        bin.name,
        free.iter().map(|s| s.len()).sum::<u64>(),
        regions.len()
    ));
    ctx.derive_binary(bin, "free", |b| {
        Ok(b.derive(|d| d.chunks = Arc::new(d.chunks.with_free(&free))))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtract_spans() {
        let taken = [Span::new(0, 10), Span::new(5, 20), Span::new(30, 40)];
        assert_eq!(
            subtract(Span::new(0, 50), &taken),
            [Span::new(20, 30), Span::new(40, 50)]
        );
        assert_eq!(subtract(Span::new(12, 18), &taken), []);
        assert_eq!(subtract(Span::new(100, 110), &taken), [Span::new(100, 110)]);
    }
}
