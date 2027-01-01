//! `shale-source-kitchenowl`: the helper of the KitchenOwl add-on (EXT-001, KOW-012). The host starts it with stdio pipes and speaks the
//! Shale Source Protocol with it; everything else is the library's.

fn main() {
    shale_addon_kitchenowl::server::serve(std::io::stdin(), std::io::stdout());
}
