//! `shale-source-forge`: the helper of the forge add-on (EXT-001, FRG-001). The host starts it with stdio pipes and speaks the Shale Source
//! Protocol with it; everything else is the library's.

fn main() {
    if let Err(e) = shale_addon_forge::server::serve(std::io::stdin(), std::io::stdout()) {
        eprintln!("shale-source-forge: {e}");
        std::process::exit(1);
    }
}
