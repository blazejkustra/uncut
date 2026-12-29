const DIPS: [&str; 2] = ["transition.dip-to-black", "transition.dip-to-white"];

/// Whether the clips at the cut play at the same time. All but the dips do, and a transition Uncut
/// doesn't know draws as a crossfade.
pub fn overlaps(module: &str) -> bool {
    !DIPS.contains(&module)
}
