//! `brand_read` and `brand_write`: the brand kits of the user and of the project.

mod kit;
mod read;
mod write;

pub use read::read;
pub use write::write;

use uncut_protocol::{BrandGet, BrandKit, BrandState, Nothing, call as ask};

use super::Call;
use crate::message::brand::Brand;

async fn state_for(call: &Call) -> Result<BrandState, String> {
    let state = ask::<BrandGet>(&call.caller.hosts().client, Nothing {}).await;
    state.map_err(|refusal| refusal.message)
}

fn in_words(state: &BrandState, kit: &str) -> String {
    let brand = Brand::of(state).unwrap_or_default();
    brand.words_of(kit)
}

fn kit_of<'a>(state: &'a BrandState, id: &str) -> Option<&'a BrandKit> {
    state.kits.iter().find(|kit| kit.id == id)
}
