//! `shale-source-zammad`: the helper of the Zammad add-on (EXT-001, EXT-106). The host starts it with stdio pipes in the add-on's
//! data folder (its working directory, EXT-022) and speaks the Shale Source Protocol with it; everything else is the library's.

use shale_addon_zammad::server::serve;
use shale_source_protocol::transport::Endpoint;

fn main() {
    let dir = match std::env::current_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("shale-source-zammad: no working directory: {e}");
            std::process::exit(1);
        }
    };
    let mut endpoint = Endpoint::new(std::io::stdin(), std::io::stdout());
    if let Err(e) = serve(&mut endpoint, &dir) {
        eprintln!("shale-source-zammad: {e}");
        std::process::exit(1);
    }
}
