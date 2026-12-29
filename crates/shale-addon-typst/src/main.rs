//! `shale-source-typst`: the helper of the Typst add-on (EXT-001, EXT-220). The host starts it with stdio pipes in the add-on's data
//! folder (its working directory, EXT-022) and speaks the Shale Source Protocol with it; everything else is the library's.

use shale_addon_typst::server::serve;

fn main() {
    if let Err(e) = serve(std::io::stdin(), std::io::stdout()) {
        eprintln!("shale-source-typst: {e}");
        std::process::exit(1);
    }
}
