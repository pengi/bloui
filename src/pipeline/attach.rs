// SPDX-License-Identifier: GPL-2.0-only
//! Attaching a linker map or a separate debug file to a binary.

use super::PipelineCtx;
use crate::Result;
use crate::model::Binary;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Parse a map file, check it against `bin`, and attach it. Cached, so a
/// rerun gives the same binary while the map file is unchanged.
pub fn attach_linkmap(
    ctx: &mut PipelineCtx,
    bin: &Arc<Binary>,
    path: &Path,
) -> Result<Arc<Binary>> {
    ctx.reads_file(path);
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let key = format!("linkmap:{}:{mtime:?}", path.display());
    ctx.derive_binary(bin, &key, |b| {
        let map = crate::linkmap::load(path)?;
        crate::linkmap::check(&map, b)?;
        Ok(b.derive(|d| d.attachments.linkmap = Some(Arc::new(map))))
    })
}

/// Attach a separate debug file to `bin`, if it matches. Cached like
/// linker maps.
pub fn attach_debug_file(
    ctx: &mut PipelineCtx,
    bin: &Arc<Binary>,
    path: &Path,
) -> Result<Arc<Binary>> {
    let name = path.display().to_string();
    let debug = ctx.open_binary(path, None, &name)?;
    let key = format!("debugfile:{}:{}", path.display(), debug.uid);
    ctx.derive_binary(bin, &key, |b| {
        crate::debuginfo::check(b, &debug)?;
        let src = crate::debuginfo::separate_source(b, &debug);
        Ok(b.derive(|d| d.attachments.debug = Some(Arc::new(src))))
    })
}

/// Look for a separate debug file for `bin` and attach the first that
/// matches. Files that are there but don't match are reported.
pub fn find_debug_file(ctx: &mut PipelineCtx, bin: &Arc<Binary>) -> Option<Arc<Binary>> {
    let roots = [PathBuf::from(crate::debuginfo::DEBUG_ROOT)];
    crate::debuginfo::candidates(bin, &roots)
        .into_iter()
        .filter(|path| path.is_file())
        .find_map(|path| use_debug_file(ctx, bin, &path))
}

/// [`attach_debug_file`], with a note; a warning if it can't be used.
pub(super) fn use_debug_file(
    ctx: &mut PipelineCtx,
    bin: &Arc<Binary>,
    path: &Path,
) -> Option<Arc<Binary>> {
    match attach_debug_file(ctx, bin, path) {
        Ok(b) => {
            ctx.note(format!("debug info from {}", path.display()));
            Some(b)
        }
        Err(e) => {
            ctx.warn(format!("debug file not used: {e}"));
            None
        }
    }
}
