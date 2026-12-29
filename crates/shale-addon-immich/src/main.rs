//! `shale-source-immich`: the helper of the Immich add-on (EXT-001, IMM-001). The host starts it with stdio pipes and speaks the Shale
//! Source Protocol with it; everything else is the library's.

fn main() {
    shale_addon_immich::server::serve(std::io::stdin(), std::io::stdout());
}
