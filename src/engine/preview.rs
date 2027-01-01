// SPDX-License-Identifier: GPL-2.0-only
//! What a block does to the bytes that reach it, for an editor.

use super::Runner;
use crate::model::{Availability, Fragment, Interner, Label, Metric, Role, Sizes};
use crate::param::DimRef;
use crate::pipeline::{Block, Pipeline, PipelineCtx, PipelineState, Selection};
use crate::registry::DimHandle;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// The most members a [`PreviewItem`] lists.
pub const MAX_MEMBERS: usize = 20;

/// What a draft of a block does. Sizes are those of the current build;
/// labels that only a base build has are listed with size 0. Lists are
/// sorted by [`Metric::Size`], biggest first, then by label.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// The bytes that reach the block.
    pub input: Sizes,
    /// The bytes that the filter keeps.
    pub kept: Sizes,
    /// All labels that reach the block, kept or not.
    pub items: Vec<PreviewItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewItem {
    /// The full text, path parts joined by `/`.
    pub label: String,
    pub sizes: Sizes,
    pub kept: bool,
    /// Bytes per `placement` label. Labels without bytes in the current
    /// build are listed only if the item has none at all.
    pub placement: Vec<(Arc<str>, Sizes)>,
    /// Lowest and end runtime address, if it has any.
    pub addresses: Option<(u64, u64)>,
    /// The biggest [`MAX_MEMBERS`] symbols inside the item. Empty for the
    /// dimension `symbol`, whose items are symbols.
    pub members: Vec<(String, Sizes)>,
    /// The number of all symbols inside the item.
    pub member_count: usize,
}

impl Runner {
    /// What `draft` does at `index`, given the stages of `pipeline` before
    /// `index`. Runs those stages if their output isn't cached. The draft
    /// counts as enabled. `Err` holds the reason why it can't run.
    pub fn preview(
        &mut self,
        pipeline: &Pipeline,
        index: usize,
        draft: &Block,
    ) -> Result<Preview, String> {
        let state = self.run_first(&pipeline.stages()[..index]);
        self.ctx.previewing(|ctx| preview(ctx, &state, draft))
    }

    /// Whether each dimension, with default parameters, can be used on the
    /// files opened before `index`: `Err` holds the reason.
    pub fn availability(
        &mut self,
        pipeline: &Pipeline,
        index: usize,
    ) -> Vec<(String, Result<(), String>)> {
        let state = self.run_first(&pipeline.stages()[..index]);
        let registry = &self.ctx.registry;
        let check = |id: &str| {
            let dim = registry
                .create_dimension(&DimRef::new(id))
                .map_err(|e| e.to_string())?;
            available(&dim, &state)
        };
        registry
            .dimensions
            .iter()
            .map(|d| (d.id().to_owned(), check(d.id())))
            .collect()
    }

    /// The selection for the dimension `by` that keeps each item holding
    /// bytes that `draft` keeps at `index`. For a change of a parameter that
    /// gives the labels other names, such as `drop`. The kind of selection
    /// stays the same; a pattern and [`Selection::everything`] don't change.
    pub fn regroup(
        &mut self,
        pipeline: &Pipeline,
        index: usize,
        draft: &Block,
        by: &DimRef,
    ) -> Result<Selection, String> {
        let select: fn(Vec<String>) -> Selection = match &draft.filter {
            _ if draft.filter.is_everything() => return Ok(draft.filter.clone()),
            Selection::Matching(_) | Selection::NotMatching(_) => return Ok(draft.filter.clone()),
            Selection::Only(_) => Selection::Only,
            Selection::AllExcept(_) => Selection::AllExcept,
        };
        let resolved = |by: &DimRef| {
            let dim = self.ctx.registry.create_dimension(by);
            dim.map(|d| d.dim_ref).map_err(|e| e.to_string())
        };
        if resolved(&draft.by)? == resolved(by)? {
            // Keeps items that no label has at the moment.
            return Ok(draft.filter.clone());
        }
        let state = self.run_first(&pipeline.stages()[..index]);
        let kept = self
            .ctx
            .previewing(|ctx| kept_groups(ctx, &state, draft, by))?;
        let listed_are_kept = matches!(draft.filter, Selection::Only(_));
        let listed = kept.into_iter().filter(|(_, k)| *k == listed_are_kept);
        Ok(select(listed.map(|(label, _)| label).collect()))
    }
}

fn available(dim: &DimHandle, state: &PipelineState) -> Result<(), String> {
    match dim.availability(state) {
        Availability::Available => Ok(()),
        Availability::Unavailable(why) => Err(why),
    }
}

/// The dimension, if it can label the binaries.
fn usable(ctx: &PipelineCtx, state: &PipelineState, by: &DimRef) -> Result<DimHandle, String> {
    let dim = ctx
        .registry
        .create_dimension(by)
        .map_err(|e| e.to_string())?;
    available(&dim, state)?;
    Ok(dim)
}

/// The fragments with only the labels of `dims`.
fn labeled(
    ctx: &mut PipelineCtx,
    state: &PipelineState,
    dims: &[&DimHandle],
) -> Result<Vec<Fragment>, String> {
    let mut fragments = state.set.fragments.clone();
    for f in &mut fragments {
        f.labels.clear();
    }
    for dim in dims {
        fragments = ctx
            .label_all(state, &fragments, dim)
            .map_err(|e| e.to_string())?;
    }
    Ok(fragments)
}

/// Sums by label.
type SizesByLabel<'a> = HashMap<&'a Label, Sizes>;

/// What one label of the block's dimension covers.
#[derive(Default)]
struct Covered<'a> {
    sizes: Sizes,
    placement: SizesByLabel<'a>,
    members: SizesByLabel<'a>,
    addresses: Option<(u64, u64)>,
}

fn preview(ctx: &mut PipelineCtx, state: &PipelineState, draft: &Block) -> Result<Preview, String> {
    let selector = draft.filter.compile().map_err(|e| e.to_string())?;
    let dim = usable(ctx, state, &draft.by)?;
    let placement = usable(ctx, state, &DimRef::new("placement"))?;
    let symbol = usable(ctx, state, &DimRef::new("symbol"))?;
    let mut dims = vec![&dim, &placement];
    if dim.id != symbol.id {
        dims.push(&symbol);
    }
    let pieces = labeled(ctx, state, &dims)?;

    let interner = &ctx.interner;
    // Labels with other parts can have the same text.
    let mut texts: HashMap<&Label, String> = HashMap::new();
    let mut by_text: HashMap<String, Covered> = HashMap::new();
    for piece in &pieces {
        let [label, place, members @ ..] = piece.labels.as_slice() else {
            unreachable!("every piece has a label per dimension");
        };
        let text = texts.entry(label).or_insert_with(|| label.text(interner));
        if !by_text.contains_key(text) {
            by_text.insert(text.clone(), Covered::default());
        }
        let item = by_text.get_mut(text).expect("inserted above");
        let sizes = current_sizes(state, piece);
        item.sizes += sizes;
        *item.placement.entry(place).or_default() += sizes;
        for member in members {
            *item.members.entry(member).or_default() += sizes;
        }
        if let Some((start, end)) = addresses(state, piece) {
            item.addresses = Some(match item.addresses {
                Some((s, e)) => (s.min(start), e.max(end)),
                None => (start, end),
            });
        }
    }

    let mut items: Vec<PreviewItem> = by_text
        .into_iter()
        .map(|(label, covered)| {
            let mut placement = by_name(covered.placement, interner);
            if !covered.sizes.is_zero() {
                placement.retain(|(_, s)| !s.is_zero());
            }
            let mut members = by_name(covered.members, interner);
            let member_count = members.len();
            members.truncate(MAX_MEMBERS);
            PreviewItem {
                sizes: covered.sizes,
                kept: selector.keeps(&label),
                placement: placement
                    .into_iter()
                    .map(|(name, s)| (name.into(), s))
                    .collect(),
                addresses: covered.addresses,
                members,
                member_count,
                label,
            }
        })
        .collect();
    sort(&mut items, |i| (&i.label, i.sizes));
    let kept = items.iter().filter(|i| i.kept);
    Ok(Preview {
        input: state.current_total(),
        kept: kept.fold(Sizes::default(), |sum, i| sum + i.sizes),
        items,
    })
}

/// The labels of `by`, and whether `draft` keeps any bytes of each.
fn kept_groups(
    ctx: &mut PipelineCtx,
    state: &PipelineState,
    draft: &Block,
    by: &DimRef,
) -> Result<BTreeMap<String, bool>, String> {
    let selector = draft.filter.compile().map_err(|e| e.to_string())?;
    let old = usable(ctx, state, &draft.by)?;
    let new = usable(ctx, state, by)?;
    let pieces = labeled(ctx, state, &[&old, &new])?;
    let mut seen: HashSet<(&Label, &Label)> = HashSet::new();
    let mut groups: BTreeMap<String, bool> = BTreeMap::new();
    for piece in &pieces {
        let (old, new) = (&piece.labels[0], &piece.labels[1]);
        if seen.insert((old, new)) {
            let keeps = selector.keeps(&old.text(&ctx.interner));
            *groups.entry(new.text(&ctx.interner)).or_default() |= keeps;
        }
    }
    Ok(groups)
}

/// The sums by the labels' text, sorted.
fn by_name(sizes: SizesByLabel, interner: &Interner) -> Vec<(String, Sizes)> {
    // Labels with other parts can have the same text.
    let mut by_text: HashMap<String, Sizes> = HashMap::new();
    for (label, s) in sizes {
        *by_text.entry(label.text(interner)).or_default() += s;
    }
    let mut out: Vec<_> = by_text.into_iter().collect();
    sort(&mut out, |(l, s)| (l, *s));
    out
}

/// Biggest first, then by label.
fn sort<T>(items: &mut [T], key: impl Fn(&T) -> (&str, Sizes)) {
    items.sort_by(|a, b| {
        let ((a, a_sizes), (b, b_sizes)) = (key(a), key(b));
        let by_size = b_sizes.get(Metric::Size).cmp(&a_sizes.get(Metric::Size));
        by_size.then_with(|| a.cmp(b))
    });
}

/// The fragment's sizes, or zero in a base build.
fn current_sizes(state: &PipelineState, f: &Fragment) -> Sizes {
    match state.binary(f.bin).role {
        Role::Current => f.sizes,
        Role::Base => Sizes::default(),
    }
}

/// Runtime start and end address of a fragment of the current build.
fn addresses(state: &PipelineState, f: &Fragment) -> Option<(u64, u64)> {
    let bin = state.binary(f.bin);
    let chunk = bin.chunks.chunk(f.chunk as usize);
    let start = chunk.vma? + (f.span.start - chunk.unified.start);
    (bin.role == Role::Current).then_some((start, start + f.span.len()))
}
