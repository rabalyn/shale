//! `shale-source-xwiki`: the helper of the XWiki add-on (EXT-001, EXT-141). The host starts it with stdio pipes in the add-on's data folder (its working
//! directory, EXT-022) and speaks the Shale Source Protocol with it; everything else is the library's.

use shale_addon_xwiki::server::serve;
use shale_source_protocol::transport::Endpoint;

fn main() {
    let mut endpoint = Endpoint::new(std::io::stdin(), std::io::stdout());
    if let Err(e) = serve(&mut endpoint) {
        eprintln!("shale-source-xwiki: {e}");
        std::process::exit(1);
    }
}
