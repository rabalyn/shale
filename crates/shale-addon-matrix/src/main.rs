//! `shale-source-matrix`: the helper of the Matrix add-on (EXT-178). The host starts it with stdio pipes in the add-on's data folder (its working
//! directory, EXT-022); everything else is the library's.

fn main() {
    // the SDK's own reason for a failed sync goes to stderr (the host keeps it in the helper's log, EXT-291) and to the account's status line (EXT-290)
    shale_addon_matrix::diag::install();
    let dir = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("shale-source-matrix: the working directory: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = shale_addon_matrix::server::run(std::io::stdin(), Box::new(std::io::stdout()), dir) {
        eprintln!("shale-source-matrix: {e}");
        std::process::exit(1);
    }
}
