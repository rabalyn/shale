//! `shale-source-zammad`: the helper of the Zammad add-on (EXT-001, EXT-106). The host starts it with stdio pipes and speaks the Shale Source Protocol with it; everything else is the library's.

use shale_addon_zammad::server::serve;
use shale_source_protocol::transport::Endpoint;

fn main() {
    let mut endpoint = Endpoint::new(std::io::stdin(), std::io::stdout());
    if let Err(e) = serve(&mut endpoint) {
        eprintln!("shale-source-zammad: {e}");
        std::process::exit(1);
    }
}
