//! `shale-source-drawio`: the helper of the draw.io add-on (EXT-001, EXT-340, DIO-090). The host starts it with stdio pipes in the add-on's data
//! folder (its working directory, EXT-022) and speaks the Shale Source Protocol with it; everything else is the library's.

use shale_addon_drawio::server::serve;

fn main() {
    if let Err(e) = serve(std::io::stdin(), std::io::stdout()) {
        eprintln!("shale-source-drawio: {e}");
        std::process::exit(1);
    }
}
