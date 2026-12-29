//! `shale-source-dokuwiki`: the helper of the DokuWiki add-on (EXT-001, EXT-143). The host starts it with stdio pipes in the add-on's
//! data folder (its working directory, EXT-022) and speaks the Shale Source Protocol with it; everything else is the library's.

use shale_addon_dokuwiki::server::serve;

fn main() {
    if let Err(e) = serve(std::io::stdin(), std::io::stdout()) {
        eprintln!("shale-source-dokuwiki: {e}");
        std::process::exit(1);
    }
}
